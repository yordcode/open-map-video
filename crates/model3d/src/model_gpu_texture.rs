//! Resident color/data images, glTF samplers and bounded upload staging.
use crate::{
    model_asset::{MaterialKey, Model},
    model_texture::{Image, Quality, Texture},
};
use anyhow::{Context, Result, ensure};
use egui_wgpu::wgpu::{self, util::DeviceExt};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
pub(crate) struct Mip {
    pub size: [u32; 2],
    pub rgba: Arc<[u8]>,
}
fn linear(value: u8) -> f64 {
    let value = value as f64 / 255.;
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}
fn encoded(value: f64) -> u8 {
    let value = value.clamp(0., 1.);
    let value = if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1. / 2.4) - 0.055
    };
    (value * 255.).round() as u8
}
#[cfg(test)]
fn mipmaps(image: &Image) -> Result<Vec<Mip>> {
    mipmaps_in_space(image, true)
}
pub(crate) fn mipmaps_in_space(image: &Image, srgb: bool) -> Result<Vec<Mip>> {
    mipmaps_for(image, srgb, Quality::Full)
}

pub(crate) fn mipmaps_for(image: &Image, srgb: bool, quality: Quality) -> Result<Vec<Mip>> {
    let [width, height] = image.size;
    ensure!(
        width > 0
            && height > 0
            && width <= 4096
            && height <= 4096
            && image.rgba.len() == width as usize * height as usize * 4,
        "Invalid GPU model image"
    );
    let source = Mip {
        size: image.size,
        rgba: image.rgba.clone(),
    };
    let extent = quality.extent(image.size);
    let mut levels = vec![if extent == image.size {
        source
    } else {
        resize(&source, extent, srgb)
    }];
    while levels.last().unwrap().size != [1, 1] {
        let last = levels.last().unwrap();
        let [w, h] = last.size;
        let size = [(w / 2).max(1), (h / 2).max(1)];
        levels.push(resize(last, size, srgb));
    }
    Ok(levels)
}

fn resize(source: &Mip, size: [u32; 2], srgb: bool) -> Mip {
    let [w, h] = source.size;
    let mut rgba = Vec::with_capacity(size[0] as usize * size[1] as usize * 4);
    for y in 0..size[1] {
        for x in 0..size[0] {
            let (x0, x1, y0, y1) = (
                x as f64 * w as f64 / size[0] as f64,
                (x + 1) as f64 * w as f64 / size[0] as f64,
                y as f64 * h as f64 / size[1] as f64,
                (y + 1) as f64 * h as f64 / size[1] as f64,
            );
            let mut sum = [0.; 4];
            for sy in y0.floor() as u32..y1.ceil() as u32 {
                for sx in x0.floor() as u32..x1.ceil() as u32 {
                    let weight = (x1.min((sx + 1) as f64) - x0.max(sx as f64))
                        * (y1.min((sy + 1) as f64) - y0.max(sy as f64));
                    let i = (sy as usize * w as usize + sx as usize) * 4;
                    for axis in 0..3 {
                        sum[axis] += if srgb {
                            linear(source.rgba[i + axis])
                        } else {
                            source.rgba[i + axis] as f64 / 255.
                        } * weight;
                    }
                    sum[3] += source.rgba[i + 3] as f64 / 255. * weight;
                }
            }
            let area = (x1 - x0) * (y1 - y0);
            rgba.extend([
                if srgb {
                    encoded(sum[0] / area)
                } else {
                    (sum[0] / area * 255.).round() as u8
                },
                if srgb {
                    encoded(sum[1] / area)
                } else {
                    (sum[1] / area * 255.).round() as u8
                },
                if srgb {
                    encoded(sum[2] / area)
                } else {
                    (sum[2] / area * 255.).round() as u8
                },
                (sum[3] / area * 255.).round() as u8,
            ]);
        }
    }
    Mip {
        size,
        rgba: rgba.into(),
    }
}
pub(crate) struct Upload {
    texture: wgpu::Texture,
    buffer: wgpu::Buffer,
    size: [u32; 2],
    row: u32,
    level: u32,
}
impl Upload {
    pub(crate) fn record(self, encoder: &mut wgpu::CommandEncoder) {
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.row),
                    rows_per_image: Some(self.size[1]),
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: self.level,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: self.size[0],
                height: self.size[1],
                depth_or_array_layers: 1,
            },
        );
    }
}
struct Resident {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}
pub(crate) fn stage_levels(
    device: &wgpu::Device,
    texture: &wgpu::Texture,
    levels: Vec<Mip>,
) -> Vec<Upload> {
    let mut staged = Vec::new();
    for (level, mip) in levels.into_iter().enumerate() {
        let row = (mip.size[0] * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let mut padded = vec![0; row as usize * mip.size[1] as usize];
        for y in 0..mip.size[1] as usize {
            padded[y * row as usize..y * row as usize + mip.size[0] as usize * 4].copy_from_slice(
                &mip.rgba[y * mip.size[0] as usize * 4..(y + 1) * mip.size[0] as usize * 4],
            );
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("model image upload"),
            contents: &padded,
            usage: wgpu::BufferUsages::COPY_SRC,
        });
        staged.push(Upload {
            texture: texture.clone(),
            buffer,
            size: mip.size,
            row,
            level: level as u32,
        });
    }

    staged
}
pub(crate) struct Materials {
    pub layout: wgpu::BindGroupLayout,
    pub bindings: BTreeMap<MaterialKey, wgpu::BindGroup>,
    images: Vec<Resident>,
    _samplers: Vec<wgpu::Sampler>,
    pending: Mutex<Vec<Upload>>,
    uploads: AtomicUsize,
    panel_image: Option<usize>,
    initial_uploads: usize,
}
impl Materials {
    pub fn new(device: &wgpu::Device, model: &Model) -> Result<Self> {
        Self::new_inner(device, model, None, None, None)
    }
    pub fn for_panel(
        device: &wgpu::Device,
        model: &Model,
        frame: &crate::model_panel::Frame,
        layout: Option<&wgpu::BindGroupLayout>,
    ) -> Result<Self> {
        frame.validate()?;
        Self::new_inner(device, model, Some(&frame.image()), layout, None)
    }
    pub fn for_vector(
        device: &wgpu::Device,
        model: &Model,
        size: [u32; 2],
        layout: Option<&wgpu::BindGroupLayout>,
    ) -> Result<Self> {
        ensure!(
            size.iter().all(|v| *v > 0 && *v <= 4096),
            "Invalid vector content extent"
        );
        Self::new_inner(device, model, None, layout, Some(size))
    }
    pub fn panel_texture(&self) -> Result<&wgpu::Texture> {
        Ok(&self.images[self.panel_image.context("Missing panel image")?].texture)
    }
    fn new_inner(
        device: &wgpu::Device,
        model: &Model,
        replacement: Option<&Image>,
        existing_layout: Option<&wgpu::BindGroupLayout>,
        vector_size: Option<[u32; 2]>,
    ) -> Result<Self> {
        ensure!(
            model.images.len() <= 32 && model.textures.len() <= 64,
            "GPU texture count exceeds budget"
        );
        ensure!(
            model
                .images
                .values()
                .map(|image| image.rgba.len())
                .sum::<usize>()
                <= 64 * 1024 * 1024,
            "GPU image pixels exceed budget"
        );
        let keys = model
            .meshes
            .iter()
            .flatten()
            .map(|part| part.material_key())
            .collect::<std::collections::BTreeSet<_>>();
        ensure!(keys.len() <= 4096, "GPU material bindings exceed 4096");
        let mut layout_entries = Vec::new();
        for slot in 0..5 {
            layout_entries.extend([
                wgpu::BindGroupLayoutEntry {
                    binding: slot * 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: slot * 2 + 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ]);
        }
        let layout = existing_layout.cloned().unwrap_or_else(|| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("model material"),
                entries: &layout_entries,
            })
        });
        let white = Image {
            encoded: Arc::from([]),
            rgba: Arc::from([255; 4]),
            size: [1, 1],
            mime: "image/png",
        };
        let mut images = Vec::new();
        let mut lookup = BTreeMap::new();
        let mut pending = Vec::new();
        let roles = model.image_roles()?;
        for (key, image, srgb) in std::iter::once(((None, true), &white, true)).chain(
            roles
                .iter()
                .map(|&(index, srgb)| ((Some(index), srgb), &model.images[&index], srgb)),
        ) {
            let image = if key.0 == Some(0) {
                replacement.unwrap_or(image)
            } else {
                image
            };
            let vector = if key.0 == Some(0) { vector_size } else { None };
            let levels = if vector.is_some() {
                Vec::new()
            } else {
                mipmaps_for(
                    image,
                    srgb,
                    if replacement.is_some() {
                        Quality::Full
                    } else {
                        model.texture_quality
                    },
                )?
            };
            let size = vector.unwrap_or_else(|| levels[0].size);
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("model sRGB image"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: if vector.is_some() {
                    32 - size[0].max(size[1]).leading_zeros()
                } else {
                    levels.len() as u32
                },
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: if srgb {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                } else {
                    wgpu::TextureFormat::Rgba8Unorm
                },
                usage: wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | if vector.is_some() {
                        wgpu::TextureUsages::RENDER_ATTACHMENT
                    } else {
                        wgpu::TextureUsages::empty()
                    },
                view_formats: &[],
            });
            pending.extend(stage_levels(device, &texture, levels));
            let view = texture.create_view(&Default::default());
            lookup.insert(key, images.len());
            images.push(Resident { texture, view });
        }
        let mut bindings = BTreeMap::new();
        let mut sampler_cache = BTreeMap::new();
        for key in &keys {
            for index in key.0 {
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    sampler_cache.entry(index)
                {
                    let texture = index
                        .map(|index| {
                            model
                                .textures
                                .get(&index)
                                .context("Missing GPU sampler texture")
                        })
                        .transpose()?;
                    entry.insert(make_sampler(device, texture));
                }
            }
        }
        let mut views = BTreeMap::new();
        for key in &keys {
            for (slot, index) in key.0.into_iter().enumerate() {
                let srgb = slot == 0 || slot == 3;
                if views.contains_key(&(index, srgb)) {
                    continue;
                }
                let texture = index
                    .map(|index| {
                        model
                            .textures
                            .get(&index)
                            .context("Missing GPU material texture")
                    })
                    .transpose()?;
                let source = texture.map(|t| t.image);
                let role = if source.is_none() { true } else { srgb };
                let image = &images[*lookup
                    .get(&(source, role))
                    .context("Missing GPU image role")?];
                let view = if texture.is_some_and(|t| {
                    matches!(
                        t.min,
                        gltf::texture::MinFilter::Nearest | gltf::texture::MinFilter::Linear
                    )
                }) {
                    image.texture.create_view(&wgpu::TextureViewDescriptor {
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                } else {
                    image.view.clone()
                };
                views.insert((index, srgb), view);
            }
        }
        for key in keys {
            let mut entries = Vec::new();
            for (slot, index) in key.0.into_iter().enumerate() {
                let srgb = slot == 0 || slot == 3;
                entries.extend([
                    wgpu::BindGroupEntry {
                        binding: slot as u32 * 2,
                        resource: wgpu::BindingResource::TextureView(&views[&(index, srgb)]),
                    },
                    wgpu::BindGroupEntry {
                        binding: slot as u32 * 2 + 1,
                        resource: wgpu::BindingResource::Sampler(&sampler_cache[&index]),
                    },
                ]);
            }
            bindings.insert(
                key,
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("sampled model material"),
                    layout: &layout,
                    entries: &entries,
                }),
            );
        }
        let samplers = sampler_cache.into_values().collect();
        let panel_image = lookup.get(&(Some(0), true)).copied();
        Ok(Self {
            layout,
            bindings,
            initial_uploads: images.len() - usize::from(vector_size.is_some()),
            images,
            _samplers: samplers,
            pending: Mutex::new(pending),
            uploads: AtomicUsize::new(0),
            panel_image,
        })
    }
    pub fn upload(&self, encoder: &mut wgpu::CommandEncoder) {
        let uploads = std::mem::take(&mut *self.pending.lock().unwrap());
        if !uploads.is_empty() {
            self.uploads
                .fetch_add(self.initial_uploads, Ordering::Relaxed);
        }
        for upload in uploads {
            upload.record(encoder);
        }
    }
    pub fn update_panel(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: &crate::model_panel::Frame,
    ) -> Result<()> {
        frame.validate()?;
        let target = &self.images[self.panel_image.context("Missing panel image slot")?].texture;
        ensure!(
            target.size().width == frame.size[0] && target.size().height == frame.size[1],
            "Panel update image extent mismatch"
        );
        self.upload(encoder);
        let levels = mipmaps_in_space(&frame.image(), true)?;
        for upload in stage_levels(device, target, levels) {
            upload.record(encoder);
        }
        self.uploads.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
    pub fn uploads(&self) -> usize {
        self.uploads.load(Ordering::Relaxed)
    }
}
fn make_sampler(device: &wgpu::Device, texture: Option<&Texture>) -> wgpu::Sampler {
    use gltf::texture::{MagFilter, MinFilter, WrappingMode};
    let wrap = |mode| match mode {
        WrappingMode::ClampToEdge => wgpu::AddressMode::ClampToEdge,
        WrappingMode::Repeat => wgpu::AddressMode::Repeat,
        WrappingMode::MirroredRepeat => wgpu::AddressMode::MirrorRepeat,
    };
    let (min, mip, lod) = match texture.map_or(MinFilter::LinearMipmapLinear, |texture| texture.min)
    {
        MinFilter::Nearest => (wgpu::FilterMode::Nearest, wgpu::FilterMode::Nearest, 32.),
        MinFilter::Linear => (wgpu::FilterMode::Linear, wgpu::FilterMode::Nearest, 32.),
        MinFilter::NearestMipmapNearest => {
            (wgpu::FilterMode::Nearest, wgpu::FilterMode::Nearest, 32.)
        }
        MinFilter::LinearMipmapNearest => {
            (wgpu::FilterMode::Linear, wgpu::FilterMode::Nearest, 32.)
        }
        MinFilter::NearestMipmapLinear => {
            (wgpu::FilterMode::Nearest, wgpu::FilterMode::Linear, 32.)
        }
        MinFilter::LinearMipmapLinear => (wgpu::FilterMode::Linear, wgpu::FilterMode::Linear, 32.),
    };
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("glTF sampler"),
        address_mode_u: wrap(texture.map_or(WrappingMode::Repeat, |texture| texture.wrap_s)),
        address_mode_v: wrap(texture.map_or(WrappingMode::Repeat, |texture| texture.wrap_t)),
        mag_filter: if texture.is_some_and(|texture| texture.mag == MagFilter::Nearest) {
            wgpu::FilterMode::Nearest
        } else {
            wgpu::FilterMode::Linear
        },
        min_filter: min,
        mipmap_filter: if mip == wgpu::FilterMode::Nearest {
            wgpu::MipmapFilterMode::Nearest
        } else {
            wgpu::MipmapFilterMode::Linear
        },
        lod_max_clamp: lod,
        ..Default::default()
    })
}
#[cfg(test)]
mod tests {
    use std::sync::Arc;

    #[test]
    fn texture_quality_caps_the_long_edge_without_changing_color_space_or_alpha() {
        use crate::model_texture::{Image, Quality};
        let source = Image {
            encoded: Arc::from([]),
            rgba: [0, 0, 0, 0, 255, 255, 255, 255].repeat(2048).into(),
            size: [4096, 1],
            mime: "image/png",
        };
        for (quality, width) in [(Quality::Balanced, 2048), (Quality::Light, 1024)] {
            for srgb in [true, false] {
                let levels = super::mipmaps_for(&source, srgb, quality).unwrap();
                assert_eq!(levels[0].size, [width, 1]);
                let channel = if srgb { 188 } else { 128 };
                assert!(
                    levels[0]
                        .rgba
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|p| *p == [channel, channel, channel, 128])
                );
                assert_eq!(
                    levels.iter().map(|level| level.rgba.len()).sum::<usize>(),
                    source.mip_bytes_for(quality)
                );
            }
        }
        let full = super::mipmaps_for(&source, true, Quality::Full).unwrap();
        assert!(Arc::ptr_eq(&full[0].rgba, &source.rgba));
        assert_eq!(Quality::Light.extent([987, 3021]), [335, 1024]);
        assert_eq!(Quality::Balanced.extent([640, 480]), [640, 480]);
    }

    #[test]
    fn numeric_map_mips_average_channels_without_color_transfer() {
        let image = crate::model_texture::Image {
            encoded: Arc::from([]),
            rgba: Arc::from([0, 0, 0, 0, 255, 255, 255, 255]),
            size: [2, 1],
            mime: "image/png",
        };
        let color = super::mipmaps_in_space(&image, true).unwrap();
        let data = super::mipmaps_in_space(&image, false).unwrap();
        assert_eq!(color[1].rgba.as_ref(), [188, 188, 188, 128]);
        assert_eq!(data[1].rgba.as_ref(), [128; 4]);
    }
    #[test]
    fn mipmaps_filter_in_linear_color_and_include_odd_edge_texels() {
        let image = crate::model_texture::Image {
            encoded: Arc::from([]),
            rgba: Arc::from([0, 0, 0, 255, 255, 255, 255, 255]),
            size: [2, 1],
            mime: "image/png",
        };
        let mip = super::mipmaps(&image).unwrap();
        assert_eq!(mip.len(), 2);
        assert_eq!(mip[1].size, [1, 1]);
        assert_eq!(mip[1].rgba.as_ref(), [188, 188, 188, 255]);
        assert_eq!(image.mip_bytes(), 12);
        let odd = crate::model_texture::Image {
            encoded: Arc::from([]),
            rgba: Arc::from([255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255]),
            size: [3, 1],
            mime: "image/png",
        };
        let mip = super::mipmaps(&odd).unwrap();
        assert_eq!(mip[1].rgba.as_ref(), [156, 156, 156, 255]);
        assert_eq!(odd.mip_bytes(), 16);
    }
}
