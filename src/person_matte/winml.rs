//! Windows ML CPU inference using the bundled OpenCV Zoo PP-HumanSeg model.
use anyhow::{Context as _, ensure};
use image::{GrayImage, RgbaImage, imageops::FilterType};
use std::sync::{Mutex, mpsc};
use windows::{
    AI::MachineLearning::{
        LearningModel, LearningModelBinding, LearningModelDevice, LearningModelDeviceKind,
        LearningModelSession, TensorFloat,
    },
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    core::{HSTRING, Interface as _},
};

const SIDE: usize = 192;
const PIXELS: usize = SIDE * SIDE;
const MODEL: &[u8] = include_bytes!("../../assets/models/pphumanseg.onnx");

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // The apartment was initialized on this same worker thread.
        unsafe { RoUninitialize() };
    }
}

struct Engine {
    session: LearningModelSession,
    input: HSTRING,
    output: HSTRING,
}

type Mask = anyhow::Result<Option<GrayImage>>;
type Request = (RgbaImage, mpsc::Sender<Mask>);
static WORKER: Mutex<Option<mpsc::SyncSender<Request>>> = Mutex::new(None);

impl Engine {
    fn new() -> anyhow::Result<Self> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("pphumanseg.onnx");
        std::fs::write(&file, MODEL)?;
        let model = LearningModel::LoadFromFilePath(&HSTRING::from(file.as_os_str()))
            .context("Could not load the bundled people segmentation model")?;
        let input = model.InputFeatures()?.GetAt(0)?.Name()?;
        let output = model.OutputFeatures()?.GetAt(0)?.Name()?;
        let device = LearningModelDevice::Create(LearningModelDeviceKind::Cpu)?;
        let session = LearningModelSession::CreateFromModelOnDevice(&model, &device)?;
        Ok(Self {
            session,
            input,
            output,
        })
    }

    fn evaluate(&self, image: &RgbaImage) -> anyhow::Result<Option<GrayImage>> {
        let mut rgb = vec![0.0; 3 * PIXELS];
        for (index, pixel) in image.pixels().enumerate() {
            for channel in 0..3 {
                rgb[channel * PIXELS + index] = f32::from(pixel[channel]) / 127.5 - 1.0;
            }
        }
        let input =
            TensorFloat::CreateFromShapeArrayAndDataArray(&[1, 3, SIDE as i64, SIDE as i64], &rgb)?;
        let binding = LearningModelBinding::CreateFromSession(&self.session)?;
        binding.Bind(&self.input, &input)?;
        let result = self.session.Evaluate(&binding, &HSTRING::new())?;
        let output = result
            .Outputs()?
            .Lookup(&self.output)?
            .cast::<TensorFloat>()?;
        let values = output.GetAsVectorView()?;
        ensure!(
            values.Size()? as usize == 2 * PIXELS,
            "Unexpected people segmentation output size"
        );
        let mut scores = vec![0.0; 2 * PIXELS];
        ensure!(
            values.GetMany(0, &mut scores)? as usize == scores.len(),
            "Incomplete people segmentation output"
        );
        ensure!(
            scores.iter().all(|value| value.is_finite()),
            "Invalid people segmentation output"
        );
        let alpha: Vec<_> = scores[PIXELS..]
            .iter()
            .map(|value| (value.clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect();
        Ok(alpha
            .iter()
            .any(|&value| value >= 128)
            .then(|| GrayImage::from_vec(SIDE as u32, SIDE as u32, alpha).unwrap()))
    }
}

// Decode threads are short-lived. Keep the model and its WinRT apartment
// together so a later video frame cannot reuse a session after RoUninitialize.
fn run(rx: mpsc::Receiver<Request>) {
    let mut engine = None;
    for (image, reply) in rx {
        let result = (|| {
            if engine.is_none() {
                // SAFETY: This dedicated thread owns the apartment. The session
                // drops before its guard, including on initialization failure.
                unsafe { RoInitialize(RO_INIT_MULTITHREADED) }
                    .context("Could not initialize Windows ML")?;
                let apartment = Apartment;
                engine = Some((Engine::new()?, apartment));
            }
            engine.as_ref().unwrap().0.evaluate(&image)
        })();
        let _ = reply.send(result);
    }
}

pub(super) fn mask(image: &RgbaImage) -> Mask {
    let image = image::imageops::resize(image, SIDE as u32, SIDE as u32, FilterType::Triangle);
    let (reply, result) = mpsc::channel();
    let mut worker = WORKER.lock().map_err(|_| anyhow::anyhow!("Windows ML worker stopped"))?;
    if worker.is_none() {
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new().name("people-mask".into()).spawn(move || run(rx))?;
        *worker = Some(tx);
    }
    if worker.as_ref().unwrap().send((image, reply)).is_err() {
        *worker = None;
        anyhow::bail!("Windows ML worker stopped");
    }
    drop(worker);
    result.recv().context("Windows ML worker stopped")?
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "requires Windows ML and OMV_PERSON_FIXTURE pointing to the astronaut portrait"]
    fn windows_people_mask_keeps_the_portrait_and_removes_background() {
        let path = std::env::var_os("OMV_PERSON_FIXTURE").expect("Set OMV_PERSON_FIXTURE");
        let image = image::open(path).unwrap().into_rgba8();
        let result = std::thread::scope(|scope| {
            scope.spawn(|| super::mask(&image)).join().unwrap().unwrap().unwrap()
        });
        assert!(result.get_pixel(96, 77)[0] > 235);
        assert!(result.get_pixel(5, 5)[0] < 25);
        assert_eq!(result, super::mask(&image).unwrap().unwrap());
    }
}
