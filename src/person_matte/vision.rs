use anyhow::{Context, ensure};
use image::GrayImage;
use objc2::{AnyThread, rc::autoreleasepool, runtime::AnyClass};
use objc2_core_video::{
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBytesPerRow, CVPixelBufferGetDataSize,
    CVPixelBufferGetHeight, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth,
    CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferUnlockBaseAddress,
    kCVPixelFormatType_OneComponent8, kCVReturnSuccess,
};
use objc2_foundation::{NSArray, NSData, NSDictionary};
use objc2_vision::{
    VNGeneratePersonSegmentationRequest, VNGeneratePersonSegmentationRequestQualityLevel,
    VNImageRequestHandler, VNRequest,
};

const MAX_VISION_SIDE: usize = 4096;

pub(super) fn available() -> bool {
    AnyClass::get(c"VNGeneratePersonSegmentationRequest").is_some()
}

pub(super) fn mask(png: &[u8], video_frame: bool) -> anyhow::Result<Option<GrayImage>> {
    ensure!(available(), "People segmentation is unavailable");
    autoreleasepool(|_| {
        let data = NSData::with_bytes(png);
        let handler = VNImageRequestHandler::initWithData_options(
            VNImageRequestHandler::alloc(),
            &data,
            &NSDictionary::new(),
        );
        // The class is present, the request stays on this thread, and one-component 8-bit
        // output is supported by Apple's person segmentation request.
        let request = unsafe {
            let request = VNGeneratePersonSegmentationRequest::new();
            let quality = if video_frame {
                VNGeneratePersonSegmentationRequestQualityLevel::Balanced
            } else {
                VNGeneratePersonSegmentationRequestQualityLevel::Accurate
            };
            request.setQualityLevel(quality);
            request.setOutputPixelFormat(kCVPixelFormatType_OneComponent8);
            request
        };
        handler
            .performRequests_error(&NSArray::<VNRequest>::from_slice(&[&request]))
            .map_err(|error| anyhow::anyhow!("{}", error.localizedDescription()))?;
        // The result type is fixed by this request. Retain the buffer through the CPU copy.
        let Some(observation) =
            (unsafe { request.results() }).and_then(|items| items.firstObject())
        else {
            return Ok(None);
        };
        let buffer = unsafe { observation.pixelBuffer() };
        let width = CVPixelBufferGetWidth(&buffer);
        let height = CVPixelBufferGetHeight(&buffer);
        ensure!(
            (1..=MAX_VISION_SIDE).contains(&width) && (1..=MAX_VISION_SIDE).contains(&height),
            "Vision returned unsupported mask dimensions ({width} × {height})"
        );
        ensure!(
            CVPixelBufferGetPixelFormatType(&buffer) == kCVPixelFormatType_OneComponent8,
            "Vision returned an unsupported mask format"
        );
        let flags = CVPixelBufferLockFlags::ReadOnly;
        // The retained result is read-only here and every successful lock is released below.
        let status = unsafe { CVPixelBufferLockBaseAddress(&buffer, flags) };
        ensure!(
            status == kCVReturnSuccess,
            "Could not read the Vision mask ({status})"
        );
        let copied = (|| {
            let address = CVPixelBufferGetBaseAddress(&buffer).cast::<u8>();
            let stride = CVPixelBufferGetBytesPerRow(&buffer);
            let count = stride
                .checked_mul(height - 1)
                .and_then(|offset| offset.checked_add(width))
                .context("Invalid Vision mask size")?;
            ensure!(
                !address.is_null() && stride >= width && count <= CVPixelBufferGetDataSize(&buffer),
                "Vision returned an incomplete mask"
            );
            let mut pixels = Vec::with_capacity(width * height);
            for row in 0..height {
                // The row is inside the locked buffer. Copy pixels without reading padding.
                let source =
                    unsafe { std::slice::from_raw_parts(address.add(row * stride), width) };
                pixels.extend_from_slice(source);
            }
            GrayImage::from_raw(width as u32, height as u32, pixels).context("Invalid Vision mask")
        })();
        // Balance the successful lock above after all reads through the address have finished.
        let _ = unsafe { CVPixelBufferUnlockBaseAddress(&buffer, flags) };
        let mask = copied?;
        if width > super::MAX_SIDE as usize || height > super::MAX_SIDE as usize {
            Ok(Some(
                image::DynamicImage::ImageLuma8(mask)
                    .resize(
                        super::MAX_SIDE,
                        super::MAX_SIDE,
                        image::imageops::FilterType::Triangle,
                    )
                    .into_luma8(),
            ))
        } else {
            Ok(Some(mask))
        }
    })
}
