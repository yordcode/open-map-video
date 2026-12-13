//! Stage one model from an archive and hand it to the normal portable asset importer.
use super::{Asset, IMPORT_EXTENSIONS, Model};
use anyhow::{Context, Result, ensure};
use eframe::egui;
use sevenz_rust2::{ArchiveReader, Password};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
};
use zip::ZipArchive;

mod rar;

const ARCHIVE_LIMIT: u64 = 128 * 1024 * 1024;
const OUTPUT_LIMIT: u64 = 128 * 1024 * 1024;
const FILE_LIMIT: u64 = 64 * 1024 * 1024;
const ENTRY_LIMIT: usize = 2048;

const SEVEN_ZIP_MEMORY_KIB: usize = 64 * 1024;

pub(crate) fn is_archive_extension(extension: &std::ffi::OsStr) -> bool {
    ["zip", "7z", "rar"]
        .iter()
        .any(|kind| extension.eq_ignore_ascii_case(kind))
}

struct Entry {
    index: usize,
    name: String,
    path: PathBuf,
    size: u64,
}

enum Source {
    Zip(ZipArchive<File>),
    SevenZip(Box<ArchiveReader<File>>),
    Rar(Box<rar::Rar>),
}

impl Source {
    fn open(path: &Path) -> Result<Self> {
        let file = File::open(path).context("Open model archive")?;
        let metadata = file.metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() <= ARCHIVE_LIMIT,
            "Model archive exceeds the 128 MiB input limit"
        );
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rar"))
        {
            return Ok(Self::Rar(Box::new(rar::Rar::open(file)?)));
        }
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("7z"))
        {
            let mut reader =
                ArchiveReader::new_with_memory_limit(file, Password::empty(), SEVEN_ZIP_MEMORY_KIB)
                    .context("Read 7z model archive directory")?;
            reader.set_thread_count(1);
            let metadata = reader.archive();
            // A solid block can require decoding entries outside the selected model folder.
            let decoded = metadata.blocks.iter().fold(0u64, |size, block| {
                size.saturating_add(block.get_unpack_size())
            });
            ensure!(
                decoded <= OUTPUT_LIMIT,
                "Model 7z archive exceeds 128 MiB when decoded"
            );
            Ok(Self::SevenZip(Box::new(reader)))
        } else {
            Ok(Self::Zip(
                ZipArchive::new(file).context("Read model ZIP directory")?,
            ))
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Zip(zip) => zip.len(),
            Self::SevenZip(reader) => reader.archive().files.len(),
            Self::Rar(rar) => rar.len(),
        }
    }

    fn describe_entry(&mut self, index: usize) -> Result<(String, u64, bool)> {
        match self {
            Self::Zip(zip) => {
                let file = zip.by_index_raw(index).context("Read model ZIP entry")?;
                ensure!(!file.is_symlink(), "Model ZIP contains a symbolic link");
                check_unix_type(file.unix_mode().unwrap_or_default())?;
                Ok((file.name()?.into_owned(), file.size(), file.is_dir()))
            }
            Self::SevenZip(reader) => {
                let file = &reader.archive().files[index];
                let attributes = file.windows_attributes();
                ensure!(!file.is_anti_item(), "Model 7z contains a deletion entry");
                ensure!(attributes & 0x400 == 0, "Model 7z contains a reparse point");
                if attributes & 0x8000 != 0 {
                    check_unix_type(attributes >> 16)?;
                }
                Ok((file.name().to_owned(), file.size(), file.is_directory()))
            }
            Self::Rar(rar) => Ok(rar.describe_entry(index)),
        }
    }

    fn stage(&mut self, root: &Path, entries: Vec<&Entry>) -> Result<()> {
        match self {
            Self::Zip(zip) => {
                for entry in entries {
                    let mut file = zip.by_index(entry.index).context("Read ZIP resource")?;
                    stage_entry(root, entry, &mut file)?;
                }
            }
            Self::SevenZip(reader) => {
                let mut remaining: HashMap<_, _> = entries
                    .into_iter()
                    .map(|entry| (entry.name.as_str(), entry))
                    .collect();
                reader
                    .for_each_entries(|file, input| {
                        if !file.is_directory()
                            && let Some(entry) = remaining.remove(file.name())
                        {
                            stage_entry(root, entry, input).map_err(|error| {
                                sevenz_rust2::Error::Other(format!("{error:#}").into())
                            })?;
                        }
                        Ok(true)
                    })
                    .context("Read 7z model resources")?;
                ensure!(
                    remaining.is_empty(),
                    "A 7z model resource could not be extracted"
                );
            }
            Self::Rar(rar) => rar.stage(root, &entries)?,
        }
        Ok(())
    }
}

fn check_unix_type(mode: u32) -> Result<()> {
    let kind = mode & 0o170000;
    ensure!(kind != 0o120000, "Model archive contains a symbolic link");
    ensure!(
        matches!(kind, 0 | 0o040000 | 0o100000),
        "Model archive contains an unsupported file type"
    );
    Ok(())
}

fn stage_entry(root: &Path, entry: &Entry, input: &mut dyn Read) -> Result<()> {
    let mut output = stage_file(root, entry)?;
    let count = io::copy(&mut input.take(entry.size + 1), &mut output)
        .with_context(|| format!("Read model resource {}", entry.path.display()))?;
    ensure!(
        count == entry.size,
        "Extracted model resource size differs from the archive directory"
    );
    Ok(())
}

fn stage_file(root: &Path, entry: &Entry) -> Result<File> {
    let path = root.join(&entry.path);
    fs::create_dir_all(path.parent().context("Missing model resource folder")?)?;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .with_context(|| format!("Stage model resource {}", entry.path.display()))
}

pub(crate) struct Archive {
    source: Source,
    entries: Vec<Entry>,
    models: Vec<usize>,
    name: String,
}

impl Archive {
    fn open(path: &Path) -> Result<Self> {
        let name = path
            .file_name()
            .context("Missing model archive filename")?
            .to_string_lossy()
            .into_owned();
        let mut source = Source::open(path)?;
        ensure!(
            source.len() <= ENTRY_LIMIT,
            "Model archive has more than {ENTRY_LIMIT} entries"
        );
        let mut entries = Vec::new();
        let mut models = Vec::new();
        let mut names = HashSet::new();
        for index in 0..source.len() {
            let (name, size, is_directory) = source.describe_entry(index)?;
            let path = portable_path(&name)?;
            if is_directory
                || path.starts_with("__MACOSX")
                || path.file_name().is_some_and(|name| {
                    name.to_string_lossy().starts_with("._") || name == ".DS_Store"
                })
            {
                continue;
            }
            ensure!(
                names.insert(name.to_lowercase().replace('\\', "/")),
                "Model archive contains duplicate filenames"
            );
            let extension = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(str::to_ascii_lowercase);
            if extension.as_deref().is_some_and(|ext| {
                !is_archive_extension(ext.as_ref()) && IMPORT_EXTENSIONS.contains(&ext)
            }) {
                models.push(entries.len());
            }
            entries.push(Entry {
                index,
                name,
                path,
                size,
            });
        }
        ensure!(
            !models.is_empty(),
            "The archive contains no supported 3D model"
        );
        models.sort_by(|&a, &b| entries[a].path.cmp(&entries[b].path));
        Ok(Self {
            source,
            entries,
            models,
            name,
        })
    }

    fn import(mut self, choice: usize) -> Result<(Asset, Model)> {
        let selected = self
            .models
            .get(choice)
            .and_then(|&index| self.entries.get(index))
            .context("Choose a model from this archive")?;
        let subtree = selected
            .path
            .parent()
            .context("Invalid model archive path")?;
        let mut extract = Vec::new();
        let mut size = 0;
        for entry in self
            .entries
            .iter()
            .filter(|entry| entry.path.starts_with(subtree))
        {
            ensure!(
                entry.size <= FILE_LIMIT,
                "A model archive resource exceeds 64 MiB"
            );
            size += entry.size;
            ensure!(
                size <= OUTPUT_LIMIT,
                "The selected model folder exceeds 128 MiB when extracted"
            );
            extract.push(entry);
        }
        let staging = tempfile::tempdir().context("Create model archive staging folder")?;
        self.source.stage(staging.path(), extract)?;
        Asset::import_animated(&staging.path().join(&selected.path))
            .with_context(|| format!("Import {} from {}", selected.path.display(), self.name))
    }
}

fn portable_path(name: &str) -> Result<PathBuf> {
    let portable = name.replace('\\', "/");
    let name = portable.strip_suffix('/').unwrap_or(&portable);
    ensure!(
        !name.is_empty() && name.len() <= 1024,
        "Invalid model archive path"
    );
    let mut path = PathBuf::new();
    for component in name.split('/') {
        ensure!(
            !component.is_empty()
                && component.len() <= 255
                && !component.ends_with(['.', ' '])
                && !component.contains(['<', '>', ':', '"', '|', '?', '*'])
                && !component.chars().any(char::is_control)
                && !reserved_windows_name(component),
            "Model archive contains a non-portable path"
        );
        path.push(component);
    }
    Ok(path)
}

fn reserved_windows_name(component: &str) -> bool {
    let stem = component
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|suffix| {
            suffix.len() == 1 && suffix.as_bytes()[0].is_ascii_digit()
                || matches!(suffix, "¹" | "²" | "³")
        })
}

pub(crate) enum Picker {
    Loading(Receiver<Result<Archive>>),
    Ready(Archive),
    Failed(String),
}

pub(crate) enum Action {
    Import(usize),
    Cancel,
}

impl Picker {
    pub(crate) fn start(path: PathBuf, ctx: egui::Context) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("model-archive-index".into())
            .spawn(move || {
                let _ = tx.send(Archive::open(&path));
                ctx.request_repaint();
            })?;
        Ok(Self::Loading(rx))
    }

    pub(crate) fn show(&mut self, ctx: &egui::Context) -> Option<Action> {
        if let Self::Loading(rx) = self {
            match rx.try_recv() {
                Ok(Ok(archive)) => *self = Self::Ready(archive),
                Ok(Err(error)) => *self = Self::Failed(format!("{error:#}")),
                Err(TryRecvError::Disconnected) => {
                    *self = Self::Failed("The archive reader stopped.".into())
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if matches!(self, Self::Ready(archive) if archive.models.len() == 1) {
            return Some(Action::Import(0));
        }
        let modal = egui::Modal::new(egui::Id::unique("model-archive-picker")).frame(crate::theme::dialog_frame(ctx)).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 40.).clamp(180., 440.));
            crate::theme::popup_header(ui, "Choose a 3D model", false);
            let mut action = None;
            match self {
                Self::Loading(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Reading archive contents…");
                    });
                }
                Self::Failed(error) => {
                    crate::theme::dialog_message(ui, error.as_str());
                }
                Self::Ready(archive) => {
                    ui.add(egui::Label::new(&archive.name).truncate());
                    egui::ScrollArea::vertical()
                        .max_height((ctx.content_rect().height() * 0.45).min(360.))
                        .show_rows(ui, ui.spacing().interact_size.y.max(24.), archive.models.len(), |ui, rows| {
                            for index in rows {
                                let path = &archive.entries[archive.models[index]].path;
                                ui.push_id(index, |ui| {
                                    let name = path.to_string_lossy();
                                    let item = ui
                                        .add(egui::Button::new(name.as_ref()).truncate())
                                        .on_hover_text(name.as_ref());
                                    if item.clicked() {
                                        action = Some(Action::Import(index));
                                    }
                                });
                            }
                        });
                }
            }
            let close = if matches!(self, Self::Failed(_)) {
                "Close"
            } else {
                "Cancel"
            };
            if ui.button(close).clicked() {
                Some(Action::Cancel)
            } else {
                action
            }
        });
        if modal.should_close() {
            Some(Action::Cancel)
        } else {
            modal.inner
        }
    }

    pub(crate) fn import(self, choice: usize) -> Option<super::ImportJob> {
        let Self::Ready(archive) = self else {
            return None;
        };
        Some(super::ImportJob::spawn(move || archive.import(choice)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sevenz_rust2::{ArchiveEntry, ArchiveWriter};
    use std::{
        io::{Cursor, Write},
        time::{Duration, Instant},
    };
    use zip::{ZipWriter, write::SimpleFileOptions};

    const STL: &[u8] = b"solid Roof
facet normal 0 0 1
outer loop
vertex 0 0 0
vertex 2 0 0
vertex 0 2 0
endloop
endfacet
endsolid Roof
";
    const OBJ: &[u8] = b"mtllib finish/wall.mtl
v 0 0 0
v 2 0 0
v 0 2 0
vt 0 0
vt 1 0
vt 0 1
usemtl wall
f 1/1 2/2 3/3
";

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let mut zip = ZipWriter::new(File::create(path).unwrap());
        for (name, contents) in entries {
            zip.start_file(
                *name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated),
            )
            .unwrap();
            zip.write_all(contents).unwrap();
        }
        zip.finish().unwrap();
    }

    #[test]
    fn model_rar_imports_solid_rar5_and_legacy_rar4_with_relative_resources() {
        use rars::{ArchiveVersion, Builder};

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("models.RAR");
        let mut texture = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(4, 4, image::Rgb([192, 96, 48]))
            .write_to(&mut texture, image::ImageFormat::Png)
            .unwrap();
        let entries: [(&str, &[u8]); 5] = [
            ("roof/Roof.stl", STL),
            ("site/stall.obj", OBJ),
            ("site/finish/wall.mtl", b"newmtl wall\nmap_Kd ../wall.png\n"),
            ("site/wall.png", texture.get_ref()),
            ("site/empty.txt", b""),
        ];
        for (version, solid) in [
            (ArchiveVersion::Rar40, false),
            (ArchiveVersion::Rar50, true),
        ] {
            let mut writer = Builder::new(version).store(!solid).solid(solid);
            for (name, bytes) in entries {
                writer
                    .add_bytes(name.as_bytes().to_vec(), bytes.to_vec(), None, None)
                    .unwrap();
            }
            writer.write_to_path(&path, None).unwrap();
            let archive = Archive::open(&path).unwrap();
            assert_eq!(archive.models.len(), 2);
            assert_eq!(
                Archive::open(&path).unwrap().import(0).unwrap().0.name,
                "Roof.stl"
            );
            let (asset, model) = archive.import(1).unwrap();
            assert_eq!(asset.name, "stall.obj");
            assert_eq!(model.images.len(), 1);
            assert_eq!(
                model.images.values().next().unwrap().rgba[..3],
                [192, 96, 48]
            );
            fs::remove_file(&path).unwrap();
            assert_eq!(asset.load_animated().unwrap().images, model.images);
        }
    }

    #[test]
    fn model_rar_refuses_modern_redirections_and_legacy_symbolic_links() {
        use rars::{ArchiveVersion, Builder};

        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("models.rar");
        for version in [ArchiveVersion::Rar40, ArchiveVersion::Rar50] {
            let mut writer = Builder::new(version).store(true);
            writer
                .add_bytes(b"Roof.stl".to_vec(), STL.to_vec(), None, None)
                .unwrap();
            writer
                .add_unix_symlink(
                    b"Other.stl".to_vec(),
                    b"Roof.stl".to_vec(),
                    false,
                    None,
                    None,
                )
                .unwrap();
            writer.write_to_path(&path, None).unwrap();
            assert!(format!("{:#}", Archive::open(&path).err().unwrap()).contains("link"));
            fs::remove_file(&path).unwrap();
        }
    }

    #[test]
    fn solid_7z_imports_a_portable_model_with_relative_resources() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("buildings.7Z");
        let mut texture = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(4, 4, image::Rgb([64, 128, 192]))
            .write_to(&mut texture, image::ImageFormat::Png)
            .unwrap();
        let entries: [(&str, &[u8]); 4] = [
            ("roof/Roof.stl", STL),
            ("site/เชียงใหม่.obj", OBJ),
            ("site/finish/wall.mtl", b"newmtl wall\nmap_Kd ../wall.png\n"),
            ("site/wall.png", texture.get_ref()),
        ];
        let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
        writer
            .push_archive_entries(
                entries
                    .iter()
                    .map(|(name, _)| ArchiveEntry::new_file(name))
                    .collect(),
                entries.iter().map(|(_, bytes)| (*bytes).into()).collect(),
            )
            .unwrap();
        writer
            .push_archive_entry(ArchiveEntry::new_file("site/notes.txt"), Some(&b""[..]))
            .unwrap();
        writer.finish().unwrap();

        let archive = Archive::open(&path).unwrap();
        assert!(matches!(&archive.source, Source::SevenZip(reader) if reader.archive().is_solid));
        assert_eq!(archive.models.len(), 2);
        assert_eq!(
            Archive::open(&path).unwrap().import(0).unwrap().0.name,
            "Roof.stl"
        );
        let (asset, model) = archive.import(1).unwrap();
        assert_eq!(asset.name, "เชียงใหม่.obj");
        assert_eq!(model.images.len(), 1);
        assert_eq!(
            model.images.values().next().unwrap().rgba[..3],
            [64, 128, 192]
        );
        drop(folder);
        let reopened = asset.load_animated().unwrap();
        assert_eq!(reopened.images, model.images);
        assert_eq!(reopened.meshes, model.meshes);
    }

    #[test]
    fn model_7z_rejects_nonportable_paths_and_symbolic_links() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("model.7z");
        for (name, attributes, expected) in [
            ("../Roof.stl", 0, "non-portable path"),
            ("Roof.stl", (0o120777 << 16) | 0x8000, "symbolic link"),
            ("Roof.stl", 0x400, "reparse point"),
        ] {
            let mut writer = ArchiveWriter::new(File::create(&path).unwrap()).unwrap();
            let mut entry = ArchiveEntry::new_file(name);
            entry.has_windows_attributes = attributes != 0;
            entry.windows_attributes = attributes;
            writer.push_archive_entry(entry, Some(STL)).unwrap();
            writer.finish().unwrap();
            let error = Archive::open(&path).err().unwrap();
            assert!(format!("{error:#}").contains(expected));
        }
    }

    #[test]
    fn model_zip_preserves_nested_materials_and_lists_distinct_meshes() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("buildings.ZIP");
        let mut texture = Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([230, 128, 34]))
            .write_to(&mut texture, image::ImageFormat::Png)
            .unwrap();
        make_zip(
            &path,
            &[
                ("site/stall.OBJ", OBJ),
                (
                    "site/finish/wall.mtl",
                    b"newmtl wall\nKd 1 1 1\nmap_Kd ../wall.png\n",
                ),
                ("site/wall.png", texture.get_ref()),
                ("roof/Roof.stl", STL),
                ("__MACOSX/site/._stall.OBJ", b"metadata"),
            ],
        );

        let archive = Archive::open(&path).unwrap();
        let models: Vec<_> = archive
            .models
            .iter()
            .map(|&index| &archive.entries[index].path)
            .collect();
        assert_eq!(
            models,
            [Path::new("roof/Roof.stl"), Path::new("site/stall.OBJ")]
        );
        let roof = Archive::open(&path).unwrap().import(0).unwrap();
        assert_eq!(roof.0.name, "Roof.stl");
        assert_eq!(roof.1.meshes[0][0].indices.len(), 3);

        let (asset, model) = archive.import(1).unwrap();
        assert_eq!(asset.name, "stall.OBJ");
        assert_eq!(model.images.len(), 1);
        assert_eq!(
            model.images.values().next().unwrap().rgba[..3],
            [230, 128, 34]
        );
        drop(folder);
        let reopened = asset.load_animated().unwrap();
        assert_eq!(reopened.images, model.images);
        assert_eq!(reopened.meshes, model.meshes);
    }

    #[test]
    fn model_zip_resolves_percent_encoded_gltf_buffer_paths() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("scene.zip");
        let reference = crate::model3d::fixture().asset.load().unwrap();
        assert!(reference.images.is_empty());
        assert_eq!(reference.buffers.len(), 1);
        let mut gltf = serde_json::to_value(reference.document.clone().into_json()).unwrap();
        gltf["buffers"][0]["uri"] = serde_json::json!("buffers/vertex%20data.bin");
        let payload = serde_json::to_vec(&gltf).unwrap();
        make_zip(
            &path,
            &[
                ("scene/เชียงใหม่.gltf", &payload),
                ("scene/buffers/vertex data.bin", &reference.buffers[0]),
            ],
        );
        let (asset, model) = Archive::open(&path).unwrap().import(0).unwrap();
        assert_eq!(asset.name, "เชียงใหม่.gltf");
        drop(folder);
        assert_eq!(model.meshes, reference.meshes);
        assert_eq!(asset.load().unwrap().meshes, model.meshes);
    }

    #[test]
    fn model_zip_rejects_nonportable_names_and_case_collisions() {
        assert_eq!(
            portable_path(r"Myanmar\models\roof.stl").unwrap(),
            Path::new("Myanmar/models/roof.stl")
        );
        for invalid in [
            "../roof.stl",
            "/roof.stl",
            "models/../roof.stl",
            "C:/roof.stl",
            "model//roof.stl",
            "models/PRN.stl",
            "models/edge. /roof.stl",
        ] {
            assert!(portable_path(invalid).is_err(), "{invalid}");
        }
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("duplicate.zip");
        make_zip(&path, &[("roof/ROOF.STL", STL), ("roof/roof.stl", STL)]);
        assert!(
            Archive::open(&path)
                .err()
                .unwrap()
                .to_string()
                .contains("duplicate filenames")
        );
    }

    #[test]
    fn model_zip_rejects_symbolic_links_and_unrecognized_archives() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("model.zip");
        make_zip(&path, &[("notes.txt", b"No model")]);
        assert!(
            Archive::open(&path)
                .err()
                .unwrap()
                .to_string()
                .contains("no supported")
        );
        let mut writer = ZipWriter::new(File::create(&path).unwrap());
        writer
            .add_symlink("model.stl", "other.stl", SimpleFileOptions::default())
            .unwrap();
        writer.finish().unwrap();
        assert!(
            Archive::open(&path)
                .err()
                .unwrap()
                .to_string()
                .contains("symbolic link")
        );
    }

    #[test]
    fn multi_model_picker_imports_the_clicked_entry() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("roofs.zip");
        make_zip(&path, &[("First.stl", STL), ("Second.stl", STL)]);
        let mut picker = Picker::Ready(Archive::open(&path).unwrap());
        let ctx = egui::Context::default();
        let mut frame = |events| {
            let mut action = None;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(640., 480.),
                    )),
                    events,
                    ..Default::default()
                },
                |_| action = picker.show(&ctx),
            );
            output.textures_delta.clear();
            (output, action)
        };
        fn selected_button(shape: &egui::Shape) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(shape) if shape.galley.text() == "Second.stl" => {
                    Some(shape.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().find_map(selected_button),
                _ => None,
            }
        }
        frame(vec![]);
        let (output, action) = frame(vec![]);
        assert!(action.is_none());
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| selected_button(&shape.shape))
            .unwrap();
        let click = |pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), click(true)]);
        let (_, action) = frame(vec![click(false)]);
        let Some(Action::Import(choice)) = action else {
            panic!("No model selected")
        };
        let mut job = picker.import(choice).unwrap();
        assert_eq!(wait_import(&mut job).name, "Second.stl");
    }

    #[test]
    fn model_zip_checks_output_budget_before_extracting_the_selected_folder() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("large.zip");
        make_zip(&path, &[("Roof.stl", STL), ("data.bin", b"resource")]);
        let mut archive = Archive::open(&path).unwrap();
        for entry in &mut archive.entries {
            entry.size = FILE_LIMIT;
        }
        archive.entries.push(Entry {
            index: archive.entries[1].index,
            name: "other.bin".into(),
            path: PathBuf::from("other.bin"),
            size: 1,
        });
        let error = archive.import(0).err().unwrap();
        assert!(error.to_string().contains("128 MiB"));
    }

    fn wait_import(job: &mut super::super::ImportJob) -> Asset {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(result) = job.poll() {
                return result.unwrap().0;
            }
            assert!(Instant::now() < deadline, "Model worker did not finish");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn single_model_zip_uses_the_existing_background_import_job() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("roof.zip");
        make_zip(&path, &[("scene/Roof.stl", STL)]);
        let ctx = egui::Context::default();
        let mut picker = Picker::start(path, ctx.clone()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let selected = loop {
            let mut action = None;
            let mut output = ctx.run_ui(egui::RawInput::default(), |_| action = picker.show(&ctx));
            output.textures_delta.clear();
            if let Some(Action::Import(index)) = action {
                break index;
            }
            assert!(Instant::now() < deadline, "ZIP picker did not finish");
            std::thread::sleep(Duration::from_millis(5));
        };
        let mut job = picker.import(selected).unwrap();
        assert_eq!(wait_import(&mut job).name, "Roof.stl");
    }
}
