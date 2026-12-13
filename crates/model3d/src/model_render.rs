//! Real depth raster acceptance for the glTF prototype.
use crate::{
    model_asset::{MaterialKey, Model},
    model_light::Light,
};
use anyhow::{Context, Result, ensure};
use egui_wgpu::wgpu::{self, util::DeviceExt};
use glam::{Mat4, Vec3, Vec4};
pub fn view_projection(eye: Vec3, target: Vec3, aspect: f32, near: f32, far: f32) -> Result<Mat4> {
    ensure!(
        eye.is_finite()
            && target.is_finite()
            && aspect.is_finite()
            && aspect > 0.
            && near.is_finite()
            && far.is_finite()
            && near > 0.
            && far > near,
        "Invalid perspective camera"
    );
    let forward = (target - eye)
        .try_normalize()
        .context("Camera has no direction")?;
    let right = forward
        .cross(Vec3::Y)
        .try_normalize()
        .context("Camera is parallel to up axis")?;
    let up = right.cross(forward);
    let view = Mat4::from_cols(
        Vec4::new(right.x, up.x, -forward.x, 0.),
        Vec4::new(right.y, up.y, -forward.y, 0.),
        Vec4::new(right.z, up.z, -forward.z, 0.),
        Vec4::new(-right.dot(eye), -up.dot(eye), forward.dot(eye), 1.),
    );
    let h = 1. / (45f32.to_radians() / 2.).tan();
    let r = far / (near - far);
    let perspective = Mat4::from_cols(
        Vec4::new(h / aspect, 0., 0., 0.),
        Vec4::new(0., h, 0., 0.),
        Vec4::new(0., 0., r, -1.),
        Vec4::new(0., 0., r * near, 0.),
    );
    Ok(perspective * view)
}
struct Targets {
    texture: wgpu::Texture,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    size: [u32; 2],
}
impl Targets {
    fn new(device: &wgpu::Device, [width, height]: [u32; 2]) -> Result<Self> {
        ensure!(
            width > 0 && height > 0 && width <= 4096 && height <= 4096,
            "Invalid model target extent"
        );
        let extent = wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        };
        let target = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("model color"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color = target.create_view(&Default::default());
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("model depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth = depth.create_view(&Default::default());
        Ok(Self {
            texture: target,
            color,
            depth,
            size: [width, height],
        })
    }
}
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Draw {
    pub texture: MaterialKey,
    pub indices: std::ops::Range<u32>,
    blended: bool,
}
struct BlendCache {
    key: Vec<(u64, u64, [u32; 16])>,
    indices: Vec<Option<wgpu::Buffer>>,
    runs: Vec<crate::model_blend::Run>,
}
pub const BLENDED_TRIANGLE_BYTES: usize = std::mem::size_of::<crate::model_blend::Triangle>();
pub(crate) fn vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRIBUTES: [wgpu::VertexAttribute; 15] = wgpu::vertex_attr_array![0=>Float32x3,1=>Float32x4,2=>Uint32,3=>Float32x2,4=>Float32,5=>Float32x3,6=>Float32x2,7=>Float32x3,8=>Float32x2,9=>Float32x2,10=>Float32x2,11=>Float32,12=>Float32x2,13=>Float32x4,14=>Float32];
    wgpu::VertexBufferLayout {
        array_stride: 132,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &ATTRIBUTES,
    }
}
pub struct Scene {
    id: u64,
    geometry_revision: u64,
    animation_source: Option<std::sync::Arc<Model>>,
    panel_source: Option<std::sync::Arc<Model>>,
    panel_frame: Option<std::sync::Arc<crate::model_panel::Frame>>,
    panel_vector: Option<std::sync::Arc<crate::model_panel::VectorFrame>>,
    vector_raster: Option<crate::model_vector::Raster>,
    image_updates: usize,
    content_allocations: usize,
    texture_uploads_before: usize,
    animated_pose: Option<std::sync::Arc<crate::model_asset::Pose>>,
    geometry_updates: usize,
    blends: Vec<crate::model_blend::Triangle>,
    blend_pipeline: wgpu::RenderPipeline,
    blend_cache: std::sync::Mutex<Option<BlendCache>>,
    blend_sorts: std::sync::atomic::AtomicUsize,
    materials: crate::model_gpu_texture::Materials,
    draws: Vec<Draw>,
    occlusion: std::sync::Mutex<Option<crate::model_surface::DepthPass>>,
    shadows: std::sync::Mutex<Option<crate::model_shadow::Pass>>,
    targets: Targets,
    uniform: wgpu::Buffer,
    bind: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    vertex: wgpu::Buffer,
    index: wgpu::Buffer,
}
struct EncodedGeometry {
    bytes: Vec<u8>,
    indices: Vec<u32>,
    draws: Vec<Draw>,
    blends: Vec<crate::model_blend::Triangle>,
}
fn encode_geometry(
    device: &wgpu::Device,
    model: &Model,
    instances: &[crate::model_asset::Instance],
    materials: &crate::model_gpu_texture::Materials,
) -> Result<EncodedGeometry> {
    let mut blends = Vec::new();
    let mut bytes = vec![];
    let mut batches = std::collections::BTreeMap::<(bool, MaterialKey), Vec<u32>>::new();
    let mut index_count = 0usize;
    let mut base = 0u32;
    for instance in instances {
        let normal_matrix = glam::Mat3::from_mat4(instance.world).inverse().transpose();
        ensure!(normal_matrix.is_finite(), "Invalid model normal matrix");
        let mesh = instance
            .geometry(&model.meshes)
            .context("Invalid mesh instance")?;
        for part in mesh {
            ensure!(
                materials.bindings.contains_key(&part.material_key()),
                "Missing GPU material texture"
            );
            ensure!(
                [part.metallic, part.roughness]
                    .iter()
                    .chain(&part.emissive)
                    .all(|v| v.is_finite() && (0.0..=1.0).contains(v)),
                "Invalid GPU material factors"
            );
            ensure!(
                part.occlusion_strength.is_finite()
                    && (0.0..=1.0).contains(&part.occlusion_strength),
                "Invalid GPU occlusion strength"
            );
            ensure!(part.normal_scale.is_finite(), "Invalid GPU normal scale");
            let cutoff = match part.alpha {
                crate::model_asset::AlphaMode::Opaque => -1.,
                crate::model_asset::AlphaMode::Blend => -2.,
                crate::model_asset::AlphaMode::Mask { cutoff } => {
                    ensure!(
                        cutoff.is_finite() && cutoff >= 0.,
                        "Invalid GPU alpha cutoff"
                    );
                    cutoff
                }
            };

            ensure!(
                base as usize + part.vertices.len() <= 4_000_000
                    && index_count + part.indices.len() <= 12_000_000
                    && (base as u64 + part.vertices.len() as u64)
                        <= device.limits().max_buffer_size / 132
                    && (index_count as u64 + part.indices.len() as u64)
                        <= device.limits().max_buffer_size / 4,
                "Render geometry exceeds budget"
            );
            for vertex in &part.vertices {
                let p = instance.world.transform_point3(Vec3::from(vertex.position));
                ensure!(p.is_finite(), "Invalid world vertex");
                for value in p.to_array().into_iter().chain(vertex.color) {
                    bytes.extend(value.to_le_bytes());
                }
                bytes.extend(
                    (u32::from(part.double_sided)
                        | (u32::from(part.unlit) << 1)
                        | (u32::from(part.normal_texture.is_some()) << 2))
                        .to_le_bytes(),
                );
                ensure!(
                    vertex.uv.iter().all(|v| v.is_finite()),
                    "Invalid GPU texture coordinates"
                );
                for value in vertex.uv {
                    bytes.extend(value.to_le_bytes());
                }
                bytes.extend(cutoff.to_le_bytes());
                let normal = normal_matrix * Vec3::from(vertex.normal);
                let normal = normal
                    .as_dvec3()
                    .try_normalize()
                    .filter(|v| v.is_finite())
                    .context("Invalid transformed model normal")?
                    .as_vec3();
                for value in normal.to_array() {
                    bytes.extend(value.to_le_bytes());
                }
                for value in [part.metallic, part.roughness]
                    .into_iter()
                    .chain(part.emissive)
                {
                    bytes.extend(value.to_le_bytes());
                }
                ensure!(
                    vertex.map_uvs.iter().flatten().all(|v| v.is_finite()),
                    "Invalid GPU material UVs"
                );
                for value in vertex
                    .map_uvs
                    .into_iter()
                    .flatten()
                    .chain(std::iter::once(part.occlusion_strength))
                {
                    bytes.extend(value.to_le_bytes());
                }
                ensure!(
                    vertex.normal_uv.iter().all(|v| v.is_finite()),
                    "Invalid GPU normal UV"
                );
                for value in vertex.normal_uv {
                    bytes.extend(value.to_le_bytes());
                }
                let tangent = if part.normal_texture.is_some() {
                    ensure!(
                        vertex.tangent.iter().all(|v| v.is_finite())
                            && vertex.tangent[3].abs() == 1.,
                        "Invalid GPU tangent"
                    );
                    let direction =
                        glam::Mat3::from_mat4(instance.world) * Vec3::from_slice(&vertex.tangent);
                    let n = normal.as_dvec3();
                    let t = direction.as_dvec3();
                    let t = (t - n * t.dot(n))
                        .try_normalize()
                        .context("Invalid transformed tangent")?
                        .as_vec3();
                    let sign = if instance.world.determinant() < 0. {
                        -1.
                    } else {
                        1.
                    };
                    [t.x, t.y, t.z, vertex.tangent[3] * sign]
                } else {
                    crate::model_tangent::fallback(normal.to_array())
                };
                for value in tangent
                    .into_iter()
                    .chain(std::iter::once(part.normal_scale))
                {
                    bytes.extend(value.to_le_bytes());
                }
            }
            ensure!(
                part.indices.len().is_multiple_of(3),
                "Render indices are not triangles"
            );
            index_count += part.indices.len();
            let mirrored = glam::Mat3::from_mat4(instance.world).determinant() < 0.;
            for triangle in part.indices.as_chunks::<3>().0 {
                let mut triangle = *triangle;
                if mirrored {
                    triangle.swap(1, 2);
                }
                for i in triangle {
                    ensure!((i as usize) < part.vertices.len(), "Invalid render index");
                }
                if part.alpha == crate::model_asset::AlphaMode::Blend {
                    ensure!(
                        blends.len() < 200_000,
                        "Blended scene exceeds 200000 triangles"
                    );
                    blends.push(crate::model_blend::Triangle {
                        positions: triangle.map(|i| {
                            instance
                                .world
                                .transform_point3(Vec3::from(part.vertices[i as usize].position))
                        }),
                        indices: triangle.map(|i| base + i),
                        texture: part.material_key(),
                    });
                }
                batches
                    .entry((
                        part.alpha == crate::model_asset::AlphaMode::Blend,
                        part.material_key(),
                    ))
                    .or_default()
                    .extend(triangle.map(|i| base + i));
            }
            base += part.vertices.len() as u32;
        }
    }
    ensure!(index_count > 0, "No triangles to render");
    let mut indices = Vec::with_capacity(index_count);
    let mut draws = Vec::with_capacity(batches.len());
    for ((blended, texture), batch) in batches {
        ensure!(
            materials.bindings.contains_key(&texture),
            "Missing GPU material texture"
        );
        let start = indices.len() as u32;
        indices.extend(batch);
        draws.push(Draw {
            texture,
            indices: start..indices.len() as u32,
            blended,
        });
    }
    if indices.is_empty() {
        indices.push(0);
    }
    Ok(EncodedGeometry {
        bytes,
        indices,
        draws,
        blends,
    })
}
fn validate_pose(model: &Model, pose: &crate::model_asset::Pose) -> Result<()> {
    ensure!(
        model.animations.is_some(),
        "Model has no embedded animations"
    );
    ensure!(
        pose.instances.len() == model.instances.len()
            && pose.instances.len() <= 4096
            && pose
                .instances
                .iter()
                .zip(&model.instances)
                .all(|(a, b)| a.mesh == b.mesh && a.node == b.node),
        "Animated pose instance identity changed"
    );
    ensure!(
        pose.bounds
            .iter()
            .all(|p| p.is_finite() && p.abs().max_element() <= 1e12)
            && pose.bounds[0].cmple(pose.bounds[1]).all(),
        "Invalid animated pose bounds"
    );
    for instance in &pose.instances {
        let m = instance.world;
        let determinant = m.determinant();
        ensure!(
            m.is_finite()
                && determinant.is_finite()
                && determinant.abs() > 1e-12
                && m.x_axis.w == 0.
                && m.y_axis.w == 0.
                && m.z_axis.w == 0.
                && m.w_axis.w == 1.,
            "Invalid animated pose matrix"
        );
    }
    Ok(())
}
impl Scene {
    pub fn new(device: &wgpu::Device, model: &Model, size: [u32; 2]) -> Result<Self> {
        ensure!(
            model.animations.is_none(),
            "Embedded animation requires sampled resident geometry; static rendering is disabled for this asset"
        );
        Self::new_impl(device, model, size, &model.instances, None, None)
    }
    fn new_impl(
        device: &wgpu::Device,
        model: &Model,
        size: [u32; 2],
        instances: &[crate::model_asset::Instance],
        frame: Option<&crate::model_panel::Frame>,
        vector_size: Option<[u32; 2]>,
    ) -> Result<Self> {
        let targets = Targets::new(device, size)?;
        let camera = Mat4::IDENTITY;
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("camera"),
            contents: &Light::default().frame(camera)?,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let materials = if let Some(size) = vector_size {
            crate::model_gpu_texture::Materials::for_vector(device, model, size, None)?
        } else if let Some(frame) = frame {
            crate::model_gpu_texture::Materials::for_panel(device, model, frame, None)?
        } else {
            crate::model_gpu_texture::Materials::new(device, model)?
        };
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{label:Some("model prototype"),source:wgpu::ShaderSource::Wgsl(r#"
struct Camera {
    vp: mat4x4<f32>, sun:vec4<f32>, settings:vec4<f32>, eye:vec4<f32>,
    ripple_origin:vec4<f32>, ripple_band:vec4<f32>, ripple_color:vec4<f32>,
    sweep_axis:vec4<f32>, sweep_color:vec4<f32>, sweep_band:vec4<f32>, metric:vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var base_color:texture_2d<f32>; @group(1) @binding(1) var base_sampler:sampler;
@group(1) @binding(2) var mr_map:texture_2d<f32>; @group(1) @binding(3) var mr_sampler:sampler;
@group(1) @binding(4) var occ_map:texture_2d<f32>; @group(1) @binding(5) var occ_sampler:sampler;
@group(1) @binding(6) var emissive_map:texture_2d<f32>; @group(1) @binding(7) var emissive_sampler:sampler;
@group(1) @binding(8) var normal_map:texture_2d<f32>; @group(1) @binding(9) var normal_sampler:sampler;
struct VOut { @builtin(position) position:vec4<f32>, @location(0) color:vec4<f32>, @location(1) @interpolate(flat) double_sided:u32, @location(2) uv:vec2<f32>, @location(3) @interpolate(flat) cutoff:f32, @location(4) normal:vec3<f32>, @location(5) model_position:vec3<f32>, @location(6) @interpolate(flat) material:vec2<f32>, @location(7) @interpolate(flat) emissive:vec3<f32>, @location(8) mr_uv:vec2<f32>, @location(9) occ_uv:vec2<f32>, @location(10) emissive_uv:vec2<f32>, @location(11) @interpolate(flat) map_strength:vec2<f32>, @location(12) normal_uv:vec2<f32>, @location(13) tangent:vec3<f32>, @location(14) bitangent:vec3<f32> };
@vertex fn vs(@location(0) position:vec3<f32>,@location(1) color:vec4<f32>,@location(2) double_sided:u32,@location(3) uv:vec2<f32>,@location(4) cutoff:f32,@location(5) normal:vec3<f32>,@location(6) material:vec2<f32>,@location(7) emissive:vec3<f32>,@location(8) mr_uv:vec2<f32>,@location(9) occ_uv:vec2<f32>,@location(10) emissive_uv:vec2<f32>,@location(11) occ_strength:f32,@location(12) normal_uv:vec2<f32>,@location(13) tangent:vec4<f32>,@location(14) normal_scale:f32)->VOut { var out:VOut; out.position=camera.vp*vec4<f32>(position,1.); out.color=color; out.double_sided=double_sided; out.uv=uv; out.cutoff=cutoff; out.normal=normal;out.model_position=position;out.material=material;out.emissive=emissive;out.mr_uv=mr_uv;out.occ_uv=occ_uv;out.emissive_uv=emissive_uv;out.map_strength=vec2<f32>(occ_strength,normal_scale);out.normal_uv=normal_uv;out.tangent=tangent.xyz;out.bitangent=cross(normal,tangent.xyz)*tangent.w;return out; }
fn direct_brdf(base:vec3<f32>, metallic:f32, roughness:f32, n:vec3<f32>, v:vec3<f32>, l:vec3<f32>)->vec3<f32> {
    let nl=max(dot(n,l),0.);let nv=max(dot(n,v),0.);
    if nl<=0. || nv<=0. {return vec3<f32>(0.);}
    let sum=l+v;let h=sum/max(length(sum),0.000001);
    let nh=clamp(dot(n,h),0.,1.);let vh=clamp(dot(v,h),0.,1.);
    let alpha=max(roughness*roughness,0.002);let a2=alpha*alpha;
    let den=nh*nh*(a2-1.)+1.;let distribution=a2/(3.141592653589793*den*den);
    let visibility=0.5/max(nv*sqrt(a2+(1.-a2)*nl*nl)+nl*sqrt(a2+(1.-a2)*nv*nv),0.000001);
    let fresnel=pow(1.-vh,5.);let dielectric=0.04+0.96*fresnel;
    let reflection=mix(vec3<f32>(dielectric),base+(vec3<f32>(1.)-base)*fresnel,metallic);
    let diffuse=(1.-metallic)*(1.-dielectric)*base/3.141592653589793;
    return (diffuse+reflection*distribution*visibility)*nl;
}
struct MapSamples { mr:vec4<f32>, occlusion:f32, emissive:vec3<f32>, normal:vec3<f32> };
fn material_samples(in:VOut)->MapSamples {return MapSamples(textureSample(mr_map,mr_sampler,in.mr_uv),textureSample(occ_map,occ_sampler,in.occ_uv).r,textureSample(emissive_map,emissive_sampler,in.emissive_uv).rgb,textureSample(normal_map,normal_sampler,in.normal_uv).rgb);}
fn unit_vector(value:vec3<f32>,fallback:vec3<f32>)->vec3<f32> {let magnitude=max(max(abs(value.x),abs(value.y)),abs(value.z));if magnitude<=0. {return fallback;}let scaled=value/magnitude;return scaled/max(length(scaled),0.000001);}
fn physical_normal(normal:vec3<f32>)->vec3<f32> {
    if all(camera.metric.xyz==vec3<f32>(1.)) {return normal;}
    return unit_vector(normal/camera.metric.xyz,normal);
}
fn tangent_sample(value:vec3<f32>,scale:f32)->vec3<f32> {
    let fallback=vec3<f32>(0.,0.,1.);
    if scale==0. || all(value.xy==vec2<f32>(0.)) {return vec3<f32>(0.,0.,select(1.,-1.,value.z<0.));}
    if value.z==0. {return unit_vector(vec3<f32>(value.xy*sign(scale),0.),fallback);}
    if abs(scale)>=abs(value.z) {return unit_vector(vec3<f32>(value.xy*sign(scale),value.z/abs(scale)),fallback);}
    return unit_vector(vec3<f32>(value.xy*(scale/abs(value.z)),sign(value.z)),fallback);
}
fn shade(in:VOut, front:bool, rgb:vec3<f32>, maps:MapSamples)->vec3<f32> {
    let base=max(rgb,vec3<f32>(0.));
    if (in.double_sided & 2u)!=0u {return base*camera.settings.y;}
    let normal=in.normal/max(length(in.normal),0.000001);
    let transformed=physical_normal(normal);
    let n=select(-transformed,transformed,front);
    if camera.settings.z>0.5 {
        var mapped=n;
        if (in.double_sided & 4u)!=0u {
            let sample=maps.normal*2.-vec3<f32>(1.);
            let tangent_normal=tangent_sample(sample,in.map_strength.y);
            let t=unit_vector(in.tangent,vec3<f32>(1.,0.,0.));let b=unit_vector(in.bitangent,vec3<f32>(0.,1.,0.));
            let evaluated=unit_vector(t*tangent_normal.x+b*tangent_normal.y+normal*tangent_normal.z,normal);
            let physical=physical_normal(evaluated);
            mapped=select(-physical,physical,front);
        }
        let ray=(camera.eye.xyz-in.model_position*camera.eye.w)*camera.metric.xyz;
        let view=ray/max(length(ray),0.000001);
        let occlusion=1.+in.map_strength.x*(maps.occlusion-1.);
        return (base*camera.settings.x*occlusion+camera.sun.w*direct_brdf(base,in.material.x*maps.mr.b,in.material.y*maps.mr.g,mapped,view,camera.sun.xyz)+in.emissive*maps.emissive)*camera.settings.y;
    }
    let illumination=camera.settings.x+camera.sun.w*max(dot(n,camera.sun.xyz),0.);
    return base*illumination*camera.settings.y;
}
fn surface_emission(position:vec3<f32>)->vec3<f32> {
    var emission=vec3<f32>(0.);
    if camera.ripple_color.w>0. {
        let distance=length(position-camera.ripple_origin.xyz);
        let spacing=camera.ripple_band.x;
        let width=camera.ripple_band.y;
        let ring=round((camera.ripple_origin.w-distance)/spacing);
        if ring>=0. && ring<camera.ripple_band.z {
            let radius=camera.ripple_origin.w-ring*spacing;
            let feather=width*0.45;
            let mask=1.-smoothstep(max(0.,width-feather),width+feather,abs(distance-radius));
            emission+=camera.ripple_color.rgb*mask/(1.+ring*0.28);
        }
    }
    if camera.sweep_color.w>0. {
        let coordinate=dot(position,camera.sweep_axis.xyz);
        let width=camera.sweep_band.x;
        let feather=width*0.55;
        let mask=1.-smoothstep(max(0.,width-feather),width+feather,abs(coordinate-camera.sweep_axis.w));
        emission+=camera.sweep_color.rgb*mask;
    }
    return emission;
}
@fragment fn fs(in:VOut,@builtin(front_facing) front:bool)->@location(0) vec4<f32> {
    let sampled=textureSample(base_color,base_sampler,in.uv);let maps=material_samples(in);
    if !front && (in.double_sided & 1u)==0u { discard; }
    if in.cutoff>=0. && sampled.a*in.color.a<in.cutoff { discard; }
    if in.cutoff < -1.5 {discard;}
    return vec4<f32>(shade(in,front,in.color.rgb*sampled.rgb,maps)+surface_emission(in.model_position),1.);
}
@fragment fn fs_blend(in:VOut,@builtin(front_facing) front:bool)->@location(0) vec4<f32> {
    let sampled=textureSample(base_color,base_sampler,in.uv);let maps=material_samples(in);
    if in.cutoff > -1.5 || (!front && (in.double_sided & 1u)==0u) {discard;}
    let alpha=clamp(sampled.a*in.color.a*camera.settings.w,0.,1.);if alpha<=0. {discard;}
    if camera.eye.w>1.5 {return vec4<f32>(sampled.rgb*camera.settings.w,alpha);}
    return vec4<f32>((shade(in,front,in.color.rgb*sampled.rgb,maps)+surface_emission(in.model_position))*alpha,alpha);
}
"#.into())});
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: None,
            bind_group_layouts: &[Some(&layout), Some(&materials.layout)],
            immediate_size: 0,
        });
        let make_pipeline = |blended: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("model depth pipeline"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    buffers: &[Some(vertex_layout())],
                    compilation_options: Default::default(),
                },
                primitive: wgpu::PrimitiveState {
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(!blended),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(if blended { "fs_blend" } else { "fs" }),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8UnormSrgb,
                        blend: blended.then_some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let pipeline = make_pipeline(false);
        let blend_pipeline = make_pipeline(true);
        let EncodedGeometry {
            bytes,
            indices,
            draws,
            blends,
        } = encode_geometry(device, model, instances, &materials)?;
        let vertex = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &bytes,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &indices
                .iter()
                .flat_map(|i| i.to_le_bytes())
                .collect::<Vec<_>>(),
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        });
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Ok(Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            geometry_revision: 0,
            animation_source: None,
            panel_source: None,
            panel_frame: None,
            panel_vector: None,
            vector_raster: None,
            image_updates: 0,
            content_allocations: 0,
            texture_uploads_before: 0,
            animated_pose: None,
            geometry_updates: 0,
            blends,
            blend_pipeline,
            blend_cache: Default::default(),
            blend_sorts: Default::default(),
            materials,
            draws,
            occlusion: Default::default(),
            shadows: Default::default(),
            targets,
            uniform,
            bind,
            pipeline,
            vertex,
            index,
        })
    }
    /// Construct rigid animated geometry at an explicit clip time, sharing immutable source data.
    pub fn new_animated(
        device: &wgpu::Device,
        model: std::sync::Arc<Model>,
        size: [u32; 2],
        clip: usize,
        time: f64,
    ) -> Result<Self> {
        let pose = std::sync::Arc::new(model.animated_pose(clip, time)?);
        Self::new_animated_with_pose(device, model, size, pose)
    }
    pub(crate) fn new_animated_with_pose(
        device: &wgpu::Device,
        model: std::sync::Arc<Model>,
        size: [u32; 2],
        pose: std::sync::Arc<crate::model_asset::Pose>,
    ) -> Result<Self> {
        validate_pose(&model, &pose)?;
        let mut scene = Self::new_impl(device, &model, size, &pose.instances, None, None)?;
        scene.animation_source = Some(model);
        scene.animated_pose = Some(pose);
        Ok(scene)
    }
    pub fn animated_bounds(&self) -> Option<[Vec3; 2]> {
        self.animated_pose.as_ref().map(|pose| pose.bounds)
    }
    pub(crate) fn panel_material_view(&self) -> Result<wgpu::TextureView> {
        Ok(self
            .materials
            .panel_texture()?
            .create_view(&Default::default()))
    }
    pub(crate) fn new_panel(
        device: &wgpu::Device,
        model: std::sync::Arc<Model>,
        frame: std::sync::Arc<crate::model_panel::Frame>,
        size: [u32; 2],
    ) -> Result<Self> {
        frame.validate()?;
        let mut scene = Self::new_impl(device, &model, size, &model.instances, Some(&frame), None)?;
        scene.panel_source = Some(model);
        scene.panel_frame = Some(frame);
        scene.image_updates = 1;
        scene.content_allocations = 1;
        Ok(scene)
    }
    pub(crate) fn new_vector_panel(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        model: std::sync::Arc<Model>,
        frame: std::sync::Arc<crate::model_panel::VectorFrame>,
        size: [u32; 2],
    ) -> Result<Self> {
        frame.validate()?;
        let mut scene = Self::new_impl(
            device,
            &model,
            size,
            &model.instances,
            None,
            Some(frame.size),
        )?;
        scene.panel_source = Some(model);
        scene.vector_raster = Some(crate::model_vector::Raster::new(device, frame.size));
        scene.content_allocations = 1;
        scene.update_vector(device, encoder, frame)?;
        Ok(scene)
    }
    pub(crate) fn update_vector(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: std::sync::Arc<crate::model_panel::VectorFrame>,
    ) -> Result<bool> {
        frame.validate()?;
        anyhow::ensure!(self.vector_raster.is_some(), "Scene is not vector content");
        if self
            .panel_vector
            .as_ref()
            .is_some_and(|old| std::sync::Arc::ptr_eq(old, &frame))
        {
            return Ok(false);
        }
        let changed_size = self
            .panel_vector
            .as_ref()
            .is_some_and(|old| old.size != frame.size);
        self.materials.upload(encoder);
        if changed_size {
            let model = self
                .panel_source
                .as_ref()
                .context("Missing vector panel geometry")?;
            let materials = crate::model_gpu_texture::Materials::for_vector(
                device,
                model,
                frame.size,
                Some(&self.materials.layout),
            )?;
            self.texture_uploads_before += self.materials.uploads();
            self.materials = materials;
            self.materials.upload(encoder);
            self.content_allocations += 1;
        }
        self.vector_raster.as_mut().unwrap().record(
            device,
            encoder,
            &frame,
            self.materials.panel_texture()?,
        )?;
        self.panel_vector = Some(frame);
        self.image_updates += 1;
        Ok(true)
    }
    pub(crate) fn vector_texture_uploads(&self) -> usize {
        self.vector_raster.as_ref().map_or(0, |r| r.uploads())
    }
    pub(crate) fn update_panel(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        frame: std::sync::Arc<crate::model_panel::Frame>,
    ) -> Result<bool> {
        frame.validate()?;
        let current = self
            .panel_frame
            .as_ref()
            .context("Scene is not a content panel")?;
        if current.size == frame.size && std::sync::Arc::ptr_eq(&current.rgba, &frame.rgba) {
            return Ok(false);
        }
        let updates = self
            .image_updates
            .checked_add(1)
            .context("Panel image update count overflow")?;
        if current.size != frame.size {
            let allocations = self
                .content_allocations
                .checked_add(1)
                .context("Panel content allocation count overflow")?;
            self.materials.upload(encoder);
            let model = self
                .panel_source
                .as_ref()
                .context("Missing panel geometry")?;
            let materials = crate::model_gpu_texture::Materials::for_panel(
                device,
                model,
                &frame,
                Some(&self.materials.layout),
            )?;
            self.texture_uploads_before = self
                .texture_uploads_before
                .checked_add(self.materials.uploads())
                .context("Panel image upload count overflow")?;
            self.materials = materials;
            self.content_allocations = allocations;
        } else {
            self.materials.update_panel(device, encoder, &frame)?;
        }
        self.panel_frame = Some(frame);
        self.image_updates = updates;
        Ok(true)
    }
    pub(crate) fn image_updates(&self) -> usize {
        self.image_updates
    }
    pub(crate) fn content_allocations(&self) -> usize {
        self.content_allocations
    }
    pub fn geometry_updates(&self) -> usize {
        self.geometry_updates
    }
    /// Stage pose bytes in encoder order, retaining buffers, images, pipelines and targets.
    pub fn update_animation(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        clip: usize,
        time: f64,
    ) -> Result<bool> {
        let model = self
            .animation_source
            .as_ref()
            .context("Scene has no animated source")?;
        let pose = std::sync::Arc::new(model.animated_pose(clip, time)?);
        self.update_pose(device, encoder, pose)
    }
    /// Internal handoff of a pose sampled from this scene's immutable model.
    pub(crate) fn update_pose(
        &mut self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        pose: std::sync::Arc<crate::model_asset::Pose>,
    ) -> Result<bool> {
        let model = self
            .animation_source
            .as_ref()
            .context("Scene has no animated source")?
            .clone();
        validate_pose(&model, &pose)?;
        if self.animated_pose.as_ref().is_some_and(|current| {
            current.instances.iter().zip(&pose.instances).all(|(a, b)| {
                a.world == b.world && a.weights == b.weights && a.palette == b.palette
            })
        }) {
            return Ok(false);
        }
        let revision = self
            .geometry_revision
            .checked_add(1)
            .context("Geometry revision overflow")?;
        let updates = self
            .geometry_updates
            .checked_add(1)
            .context("Geometry update count overflow")?;
        let geometry = encode_geometry(device, &model, &pose.instances, &self.materials)?;
        ensure!(
            geometry.bytes.len() as u64 == self.vertex.size()
                && geometry.indices.len() as u64 * 4 == self.index.size()
                && geometry.draws == self.draws,
            "Animated geometry topology changed"
        );
        let indices = geometry
            .indices
            .iter()
            .flat_map(|index| index.to_le_bytes())
            .collect::<Vec<_>>();
        let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("animated vertex staging"),
            contents: &geometry.bytes,
            usage: wgpu::BufferUsages::COPY_SRC,
        });
        let index = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("animated index staging"),
            contents: &indices,
            usage: wgpu::BufferUsages::COPY_SRC,
        });
        encoder.copy_buffer_to_buffer(&vertices, 0, &self.vertex, 0, self.vertex.size());
        encoder.copy_buffer_to_buffer(&index, 0, &self.index, 0, self.index.size());
        self.blends = geometry.blends;
        self.animated_pose = Some(pose);
        self.geometry_revision = revision;
        self.geometry_updates = updates;
        *self.blend_cache.lock().unwrap() = None;
        Ok(true)
    }
    pub fn resize(&mut self, device: &wgpu::Device, size: [u32; 2]) -> Result<bool> {
        if self.targets.size == size {
            return Ok(false);
        }
        self.targets = Targets::new(device, size)?;
        Ok(true)
    }
    pub fn color_texture(&self) -> &wgpu::Texture {
        &self.targets.texture
    }
    pub fn color_view(&self) -> &wgpu::TextureView {
        &self.targets.color
    }
    pub(crate) fn depth_view(&self) -> &wgpu::TextureView {
        &self.targets.depth
    }
    pub(crate) fn texture_uploads(&self) -> usize {
        self.texture_uploads_before + self.materials.uploads()
    }
    pub(crate) fn surface_uploads(&self) -> usize {
        self.occlusion
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |pass| pass.uploads)
    }
    pub(crate) fn shadow_allocations(&self) -> usize {
        self.shadows
            .lock()
            .unwrap()
            .as_ref()
            .map_or(0, |pass| pass.allocations)
    }
    pub(crate) fn clear_ground(&self, encoder: &mut wgpu::CommandEncoder) {
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("clear model ground"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.targets.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
    }
    pub(crate) fn record_shadow(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        request: crate::model_shadow::GroundShadow,
        destination: &Scene,
    ) -> Result<()> {
        request.validate()?;
        if !request.active() {
            return Ok(());
        }
        self.materials.upload(encoder);
        let mut state = self.shadows.lock().unwrap();
        let pass = state.get_or_insert_with(|| {
            crate::model_shadow::Pass::new(device, &self.materials.layout, destination.targets.size)
        });
        pass.resize(device, destination.targets.size);
        pass.record(
            device,
            encoder,
            request,
            &self.vertex,
            &self.index,
            &self.draws,
            &self.materials,
            &destination.targets.color,
            &destination.targets.depth,
        );
        Ok(())
    }
    pub(crate) fn record_occluder(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        mesh: std::sync::Arc<crate::model_surface::Occluder>,
    ) -> Result<()> {
        let mut state = self.occlusion.lock().unwrap();
        if let Some(pass) = state.as_mut() {
            pass.update(device, mesh)?;
        } else {
            *state = Some(crate::model_surface::DepthPass::new(device, mesh)?);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("map occlusion"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.targets.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        state.as_ref().unwrap().draw(&mut pass);
        Ok(())
    }
    pub fn record(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        camera: Mat4,
        clear: wgpu::Color,
    ) -> Result<()> {
        self.record_lit(device, encoder, camera, Light::default(), clear)
    }
    pub fn record_lit(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        camera: Mat4,
        light: Light,
        clear: wgpu::Color,
    ) -> Result<()> {
        self.record_into(device, encoder, camera, light, self, Some(clear))?;
        Self::record_blended(device, encoder, &[(self, camera)], self)
    }
    pub(crate) fn blend_sorts(&self) -> usize {
        self.blend_sorts.load(std::sync::atomic::Ordering::Relaxed)
    }
    pub(crate) fn record_blended(
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        scenes: &[(&Scene, Mat4)],
        destination: &Scene,
    ) -> Result<()> {
        if scenes.iter().all(|(scene, _)| scene.blends.is_empty()) {
            return Ok(());
        }
        let key = scenes
            .iter()
            .map(|(scene, matrix)| {
                (
                    scene.id,
                    scene.geometry_revision,
                    matrix.to_cols_array().map(f32::to_bits),
                )
            })
            .collect::<Vec<_>>();
        let mut cached = destination.blend_cache.lock().unwrap();
        if cached.as_ref().is_none_or(|cache| cache.key != key) {
            let inputs = scenes
                .iter()
                .map(|(scene, matrix)| (scene.blends.as_slice(), *matrix))
                .collect::<Vec<_>>();
            let plan = crate::model_blend::plan(&inputs)?;
            let indices = plan
                .indices
                .into_iter()
                .map(|indices| {
                    if indices.is_empty() {
                        None
                    } else {
                        Some(
                            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("sorted transparent indices"),
                                contents: &indices
                                    .iter()
                                    .flat_map(|i| i.to_le_bytes())
                                    .collect::<Vec<_>>(),
                                usage: wgpu::BufferUsages::INDEX,
                            }),
                        )
                    }
                })
                .collect();
            *cached = Some(BlendCache {
                key,
                indices,
                runs: plan.runs,
            });
            destination
                .blend_sorts
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        let cached = cached.as_ref().unwrap();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sorted transparent models"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &destination.targets.color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &destination.targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        for run in &cached.runs {
            let scene = scenes[run.scene].0;
            pass.set_pipeline(&scene.blend_pipeline);
            pass.set_bind_group(0, &scene.bind, &[]);
            pass.set_bind_group(1, &scene.materials.bindings[&run.texture], &[]);
            pass.set_vertex_buffer(0, scene.vertex.slice(..));
            pass.set_index_buffer(
                cached.indices[run.scene].as_ref().unwrap().slice(..),
                wgpu::IndexFormat::Uint32,
            );
            pass.draw_indexed(run.indices.clone(), 0, 0..1);
        }
        Ok(())
    }
    /// Draw resident geometry into a compatible scene's targets, retaining depth after the first draw.
    pub(crate) fn record_into(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        camera: Mat4,
        light: Light,
        destination: &Scene,
        clear: Option<wgpu::Color>,
    ) -> Result<()> {
        self.record_into_opacity(device, encoder, camera, light, 1., destination, clear)
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn record_into_opacity(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        camera: Mat4,
        light: Light,
        opacity: f32,
        destination: &Scene,
        clear: Option<wgpu::Color>,
    ) -> Result<()> {
        ensure!(camera.is_finite(), "Invalid model camera");
        self.materials.upload(encoder);
        let mut frame = light.frame_with_opacity(camera, opacity)?;
        // The reserved eye.w sentinel distinguishes already-premultiplied vector content.
        if self.vector_raster.is_some() {
            frame[108..112].copy_from_slice(&2f32.to_le_bytes());
        }
        let camera = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("model frame camera"),
            contents: &frame,
            usage: wgpu::BufferUsages::COPY_SRC,
        });
        // Keep camera updates ordered with their depth pass, even when several passes share an encoder.
        encoder.copy_buffer_to_buffer(&camera, 0, &self.uniform, 0, frame.len() as u64);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("3D prototype"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &destination.targets.color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &destination.targets.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: if clear.is_some() {
                            wgpu::LoadOp::Clear(1.)
                        } else {
                            wgpu::LoadOp::Load
                        },
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind, &[]);
            pass.set_vertex_buffer(0, self.vertex.slice(..));
            pass.set_index_buffer(self.index.slice(..), wgpu::IndexFormat::Uint32);
            for draw in self.draws.iter().filter(|draw| !draw.blended) {
                pass.set_bind_group(1, &self.materials.bindings[&draw.texture], &[]);
                pass.draw_indexed(draw.indices.clone(), 0, 0..1);
            }
        }
        Ok(())
    }
}
#[cfg(any(test, feature = "capture"))]
pub fn render(model: &Model, camera: Mat4, size: [u32; 2]) -> Result<Vec<u8>> {
    render_lit(model, camera, size, Light::default())
}
#[cfg(any(test, feature = "capture"))]
pub fn render_lit(
    model: &Model,
    camera: Mat4,
    [width, height]: [u32; 2],
    light: Light,
) -> Result<Vec<u8>> {
    ensure!(
        width > 0 && height > 0 && width <= 4096 && height <= 4096 && camera.is_finite(),
        "Invalid render extent/camera"
    );
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .context("No GPU adapter")?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let scene = Scene::new(&device, model, [width, height])?;
    let row = (width * 4).div_ceil(256) * 256;
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: row as u64 * height as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    scene.record_lit(
        &device,
        &mut encoder,
        camera,
        light,
        wgpu::Color {
            r: 0.035 / 12.92,
            g: ((0.055f64 + 0.055) / 1.055).powf(2.4),
            b: ((0.09f64 + 0.055) / 1.055).powf(2.4),
            a: 1.0,
        },
    )?;
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture: scene.color_texture(),
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
    device.poll(wgpu::PollType::wait_indefinitely())?;
    rx.recv()??;
    let mapped = readback.slice(..).get_mapped_range()?;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for data in mapped.chunks(row as usize) {
        pixels.extend_from_slice(&data[..(width * 4) as usize]);
    }
    drop(mapped);
    readback.unmap();
    Ok(pixels)
}
#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;
    fn textured_model() -> Model {
        let (mut json, bytes) = crate::model_texture::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None).unwrap()
    }
    #[test]
    #[ignore = "requires GPU"]
    fn generated_normal_map_matches_independently_baked_shading_normal() {
        use base64::Engine as _;
        use serde_json::json;
        let (mut json, bytes) = crate::model_texture::fixture();
        json["nodes"] = json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = json!([0]);
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 128, 255, 0]))
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        json["images"][0]["uri"] = json!(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png.into_inner())
        ));
        json["materials"] = json!([{"pbrMetallicRoughness":{"baseColorFactor":[0.5,0.5,0.5,1],"metallicFactor":0,"roughnessFactor":1},"normalTexture":{"index":0}}]);
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let light = Light {
            direction: Vec3::X,
            strength: 1.,
            ambient: 0.,
            brightness: 1.,
            pbr: true,
            surface: Default::default(),
            metric: Vec3::ONE,
        };
        let mut model = crate::model_asset::load_bytes(
            &crate::model_asset::tests::glb(json.clone(), bytes.clone()),
            None,
        )
        .unwrap();
        let frame = render_lit(&model, camera, [128, 128], light).unwrap();
        let mut baked =
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap();
        baked.meshes[0][0].normal_texture = None;
        let normal = Vec3::new(1., 1. / 255., 1.).normalize().to_array();
        for v in &mut baked.meshes[0][0].vertices {
            v.normal = normal;
        }
        let expected = render_lit(&baked, camera, [128, 128], light).unwrap();
        assert!(
            frame
                .iter()
                .zip(&expected)
                .all(|(a, b)| a.abs_diff(*b) <= 2)
        );
        assert!(
            frame[(75 * 128 + 64) * 4] > 60,
            "normal RGB must be linear and alpha ignored"
        );
        for alpha in [
            crate::model_asset::AlphaMode::Mask { cutoff: 0.5 },
            crate::model_asset::AlphaMode::Blend,
        ] {
            model.meshes[0][0].alpha = alpha;
            baked.meshes[0][0].alpha = alpha;
            for v in &mut model.meshes[0][0].vertices {
                v.color[3] = 0.5;
            }
            for v in &mut baked.meshes[0][0].vertices {
                v.color[3] = 0.5;
            }
            let a = render_lit(&model, camera, [128, 128], light).unwrap();
            let b = render_lit(&baked, camera, [128, 128], light).unwrap();
            assert!(a.iter().zip(&b).all(|(a, b)| a.abs_diff(*b) <= 2));
        }
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Opaque;
        model.meshes[0][0].unlit = true;
        let unlit = render_lit(&model, camera, [128, 128], light).unwrap();
        assert!(unlit[(75 * 128 + 64) * 4].abs_diff(188) <= 2);
        image::save_buffer(
            std::env::temp_dir().join("omv_normal_map.png"),
            &frame,
            128,
            128,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU"]
    fn authored_normal_frames_follow_scale_handedness_node_transforms_and_back_faces() {
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let back = view_projection(Vec3::new(0., 0., -4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let shear = Mat4::from_cols(
            Vec4::new(2., 0.5, 0., 0.),
            Vec4::new(0.4, 1., 0., 0.),
            Vec4::new(0.2, 0.3, 0.5, 0.),
            Vec4::W,
        );
        for (scale, sign, node, camera) in [
            (0., 1., Mat4::IDENTITY, camera),
            (0.5, 1., Mat4::IDENTITY, camera),
            (1., -1., Mat4::IDENTITY, camera),
            (-2., -1., Mat4::IDENTITY, camera),
            (f32::MAX, 1., Mat4::IDENTITY, camera),
            (1., 1., Mat4::from_scale(Vec3::new(-2., 1., 0.5)), camera),
            (1., -1., shear, camera),
            (1., 1., Mat4::IDENTITY, back),
        ] {
            let mut model = textured_model();
            model.instances[0].world = node;
            let mut image = model.images[&0].clone();
            image.size = [1, 1];
            image.rgba = std::sync::Arc::from([128, 255, 255, 0]);
            model.images.insert(0, image);
            let part = &mut model.meshes[0][0];
            part.texture = None;
            part.normal_texture = Some(0);
            part.normal_scale = scale;
            part.metallic = 0.;
            part.roughness = 1.;
            part.double_sided = true;
            for v in &mut part.vertices {
                v.normal = [0., 0., 1.];
                v.tangent = [1., 0., 0., sign];
                v.color = [0.5, 0.5, 0.5, 1.];
            }
            let light = Light {
                direction: Vec3::new(1., 1., 1.).normalize(),
                strength: 1.,
                ambient: 0.01,
                brightness: 1.,
                pbr: true,
                surface: Default::default(),
                metric: Vec3::ONE,
            };
            let frame = render_lit(&model, camera, [128, 128], light).unwrap();
            let linear = node.as_dmat4();
            let normal_matrix = glam::DMat3::from_mat4(linear).inverse().transpose();
            let n = (normal_matrix * glam::DVec3::Z).normalize();
            let t = linear.transform_vector3(glam::DVec3::X).normalize();
            let w = sign as f64 * linear.determinant().signum();
            let b = n.cross(t) * w;
            let tex = glam::DVec3::new(scale as f64 / 255., scale as f64, 1.).normalize();
            let expected_normal = (t * tex.x + b * tex.y + n * tex.z).normalize();
            let source_normal = (normal_matrix.inverse() * expected_normal)
                .normalize()
                .as_vec3()
                .to_array();
            model.meshes[0][0].normal_texture = None;
            for v in &mut model.meshes[0][0].vertices {
                v.normal = source_normal;
            }
            let expected = render_lit(&model, camera, [128, 128], light).unwrap();
            assert!(
                frame
                    .iter()
                    .zip(&expected)
                    .all(|(a, b)| a.abs_diff(*b) <= 3),
                "scale {scale}, handedness {sign}, node {node:?}"
            );
        }
    }
    #[test]
    #[ignore = "requires GPU"]
    fn generated_curved_normal_map_changes_surface_highlights() {
        let mut model = textured_model();
        model.images.clear();
        model.textures.clear();
        let mut pixels = Vec::new();
        for y in 0..16 {
            for x in 0..16 {
                let nx = 0.5 * (std::f32::consts::TAU * x as f32 / 8.).sin();
                let ny = 0.5 * (std::f32::consts::TAU * y as f32 / 8.).sin();
                let nz = (1. - nx * nx - ny * ny).sqrt();
                pixels.extend([
                    ((nx + 1.) * 127.5).round() as u8,
                    ((ny + 1.) * 127.5).round() as u8,
                    ((nz + 1.) * 127.5).round() as u8,
                    0,
                ]);
            }
        }
        model.images.insert(
            0,
            crate::model_texture::Image {
                encoded: std::sync::Arc::from([]),
                rgba: pixels.into(),
                size: [16, 16],
                mime: "image/png",
            },
        );
        model.textures.insert(
            0,
            crate::model_texture::Texture {
                image: 0,
                wrap_s: gltf::texture::WrappingMode::Repeat,
                wrap_t: gltf::texture::WrappingMode::Repeat,
                mag: gltf::texture::MagFilter::Linear,
                min: gltf::texture::MinFilter::LinearMipmapLinear,
            },
        );
        let part = &mut model.meshes[0][0];
        part.texture = None;
        part.normal_texture = Some(0);
        part.normal_scale = 0.8;
        part.metallic = 1.;
        part.roughness = 0.4;
        let mut vertex = part.vertices[0].clone();
        vertex.color = [0.65, 0.3, 0.08, 1.];
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for ring in 0..=24 {
            let v = ring as f32 / 24.;
            let theta = std::f32::consts::PI * v;
            for segment in 0..=48 {
                let u = segment as f32 / 48.;
                let phi = std::f32::consts::TAU * u;
                vertex.position = [
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                ];
                vertex.normal = vertex.position;
                vertex.normal_uv = [u, v];
                vertices.push(vertex.clone());
            }
        }
        for ring in 0..24 {
            for segment in 0..48 {
                let a = ring * 49 + segment;
                let b = a + 1;
                let c = a + 49;
                let d = c + 1;
                indices.extend([a, b, c, b, d, c]);
            }
        }
        let prepared =
            crate::model_tangent::prepare(vertices, indices, false, None, true, 1_000_000, &mut 0)
                .unwrap();
        part.vertices = prepared.0;
        part.indices = prepared.1;
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let light = Light {
            direction: Vec3::new(1., 1., 3.).normalize(),
            strength: 2.,
            ambient: 0.025,
            brightness: 1.,
            pbr: true,
            surface: Default::default(),
            metric: Vec3::ONE,
        };
        let mapped = render_lit(&model, camera, [256, 256], light).unwrap();
        model.meshes[0][0].normal_texture = None;
        let plain = render_lit(&model, camera, [256, 256], light).unwrap();
        assert!(
            mapped
                .iter()
                .zip(&plain)
                .filter(|(a, b)| a.abs_diff(**b) > 10)
                .count()
                > 1000
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_normal_mapped_sphere.png"),
            &mapped,
            256,
            256,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU"]
    fn material_maps_use_numeric_gb_ambient_only_occlusion_and_srgb_emission() {
        use base64::Engine as _;
        use serde_json::json;
        let (mut json, bytes) = crate::model_texture::fixture();
        json["nodes"] = json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = json!([0]);
        let encode = |rgba: Vec<u8>| {
            let mut png = std::io::Cursor::new(Vec::new());
            image::RgbaImage::from_raw(1, 1, rgba)
                .unwrap()
                .write_to(&mut png, image::ImageFormat::Png)
                .unwrap();
            format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(png.into_inner())
            )
        };
        json["images"] = json!([{"uri":encode(vec![7,128,64,0])},{"uri":encode(vec![64,233,17,0])},{"uri":encode(vec![128,64,32,0])}]);
        json["textures"] = json!([{"source":0},{"source":1},{"source":2}]);
        json["materials"] = json!([{"pbrMetallicRoughness":{"baseColorFactor":[0.5,0.5,0.5,1],"metallicFactor":0.8,"roughnessFactor":0.9,"metallicRoughnessTexture":{"index":0}},"occlusionTexture":{"index":1,"strength":0.5},"emissiveTexture":{"index":2},"emissiveFactor":[0.5,0.25,1]}]);
        let camera = glam::camera::rh::proj::directx::orthographic(-2., 2., -2., 2., 0.1, 10.)
            * glam::camera::rh::view::look_at_mat4(Vec3::new(0., 0., 4.), Vec3::ZERO, Vec3::Y);
        let light = Light {
            direction: Vec3::Z,
            strength: 1.,
            ambient: 0.2,
            brightness: 1.,
            pbr: true,
            surface: Default::default(),
            metric: Vec3::ONE,
        };
        for mode in ["OPAQUE", "MASK", "BLEND"] {
            json["materials"][0]["alphaMode"] = json!(mode);
            let mut model = crate::model_asset::load_bytes(
                &crate::model_asset::tests::glb(json.clone(), bytes.clone()),
                None,
            )
            .unwrap();
            let frame = render_lit(&model, camera, [128, 128], light).unwrap();
            let pixel = &frame[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3];
            let m = 0.8 * 64. / 255.;
            let r: f64 = 0.9 * 128. / 255.;
            let specular = 1. / (4. * std::f64::consts::PI * r.powi(4));
            let brdf = (1. - m) * 0.96 * 0.5 / std::f64::consts::PI
                + ((1. - m) * 0.04 + m * 0.5) * specular;
            for (channel, (texel, factor)) in [(128., 0.5), (64., 0.25), (32., 1.)]
                .into_iter()
                .enumerate()
            {
                let encoded: f64 = texel / 255.;
                let emission = ((encoded + 0.055) / 1.055).powf(2.4) * factor;
                let linear = 0.5 * 0.2 * (1. + 0.5 * (64. / 255. - 1.)) + brdf + emission;
                let expected = (255. * (1.055 * linear.powf(1. / 2.4) - 0.055)).round() as u8;
                assert!(
                    pixel[channel].abs_diff(expected) <= 3,
                    "{mode}: {pixel:?} expected channel {channel}={expected}"
                );
            }
            let emission = render_lit(
                &model,
                camera,
                [128, 128],
                Light {
                    strength: 0.,
                    ambient: 0.,
                    ..light
                },
            )
            .unwrap();
            let p = &emission[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3];
            assert!(
                p.iter()
                    .zip([92u8, 30, 32])
                    .all(|(a, b)| a.abs_diff(b) <= 2),
                "sRGB emissive map: {p:?}"
            );
            let original_emission = model.meshes[0][0].emissive;
            model.meshes[0][0].emissive = [0.; 3];
            model.meshes[0][0].occlusion_strength = 1.;
            let ambient = render_lit(
                &model,
                camera,
                [128, 128],
                Light {
                    strength: 0.,
                    ambient: 1.,
                    ..light
                },
            )
            .unwrap();
            assert!(
                ambient[(75 * 128 + 64) * 4].abs_diff(99) <= 2,
                "occlusion R must remain numeric, not sRGB"
            );
            model.meshes[0][0].emissive = original_emission;
            model.meshes[0][0].occlusion_strength = 0.5;
            let direct = render_lit(
                &model,
                camera,
                [128, 128],
                Light {
                    ambient: 0.,
                    ..light
                },
            )
            .unwrap();
            let mut image = model.images[&1].rgba.to_vec();
            image[0] = 255;
            model.images.get_mut(&1).unwrap().rgba = image.into();
            assert!(
                direct
                    == render_lit(
                        &model,
                        camera,
                        [128, 128],
                        Light {
                            ambient: 0.,
                            ..light
                        }
                    )
                    .unwrap(),
                "occlusion must not change direct light or emission"
            );
        }
    }
    #[test]
    #[ignore = "requires GPU"]
    fn map_uvs_and_shared_image_color_roles_are_independent() {
        use serde_json::json;
        let (mut json, bytes) = crate::model_texture::fixture();
        json["nodes"] = json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = json!([0]);
        json["materials"] = json!([{"pbrMetallicRoughness":{"baseColorFactor":[0.5,0.5,0.5,1],"metallicRoughnessTexture":{"index":0,"extensions":{"KHR_texture_transform":{"scale":[0,0],"offset":[0.75,0.25]}}}},"occlusionTexture":{"index":0,"extensions":{"KHR_texture_transform":{"scale":[0,0],"offset":[0.25,0.75]}}},"emissiveTexture":{"index":0,"extensions":{"KHR_texture_transform":{"scale":[0,0],"offset":[0.25,0.25]}}},"emissiveFactor":[0.2,0.2,0.2]}]);
        let model =
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap();
        assert_eq!(model.image_roles().unwrap().len(), 2);
        assert_eq!(
            model.gpu_image_bytes().unwrap(),
            model.images[&0].mip_bytes() * 2
        );
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let light = Light {
            direction: Vec3::Z,
            strength: 0.,
            ambient: 0.8,
            brightness: 1.,
            pbr: true,
            surface: Default::default(),
            metric: Vec3::ONE,
        };
        let frame = render_lit(&model, camera, [128, 128], light).unwrap();
        let pixel = &frame[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3];
        assert!(
            pixel[0].abs_diff(124) <= 2 && pixel[1] < 3 && pixel[2] < 3,
            "independent map UVs: {pixel:?}"
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_model_material_maps.png"),
            &frame,
            128,
            128,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU"]
    fn complete_map_binding_keys_preserve_opaque_and_transparent_materials() {
        let mut model = textured_model();
        let mut image = model.images[&0].clone();
        image.size = [1, 1];
        image.rgba = std::sync::Arc::from([0, 255, 0, 255]);
        model.images.insert(1, image);
        let mut texture = model.textures[&0].clone();
        texture.image = 1;
        model.textures.insert(1, texture);
        let part = &mut model.meshes[0][0];
        part.texture = None;
        part.maps = [None, None, Some(0)];
        part.emissive = [1.; 3];
        for v in &mut part.vertices {
            v.map_uvs[2] = [0.25, 0.25];
            v.position[0] -= 1.1;
        }
        let mut other = part.clone();
        other.maps[2] = Some(1);
        for v in &mut other.vertices {
            v.position[0] += 2.2;
        }
        model.meshes[0].push(other);
        let camera = glam::camera::rh::proj::directx::orthographic(-3., 3., -2., 2., 0.1, 10.)
            * glam::camera::rh::view::look_at_mat4(Vec3::new(0., 0., 4.), Vec3::ZERO, Vec3::Y);
        let light = Light {
            direction: Vec3::Z,
            strength: 0.,
            ambient: 0.,
            brightness: 1.,
            pbr: true,
            surface: Default::default(),
            metric: Vec3::ONE,
        };
        let frame = render_lit(&model, camera, [192, 128], light).unwrap();
        assert_eq!(
            &frame[(75 * 192 + 60) * 4..(75 * 192 + 60) * 4 + 3],
            &[255, 0, 0]
        );
        assert_eq!(
            &frame[(75 * 192 + 132) * 4..(75 * 192 + 132) * 4 + 3],
            &[0, 255, 0]
        );
        for (index, part) in model.meshes[0].iter_mut().enumerate() {
            part.alpha = crate::model_asset::AlphaMode::Blend;
            for v in &mut part.vertices {
                v.position[0] += if index == 0 { 1.1 } else { -1.1 };
                v.position[2] = -(index as f32) * 0.2;
                v.color[3] = 0.5;
            }
        }
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let a = render_lit(&model, camera, [128, 128], light).unwrap();
        model.meshes[0].reverse();
        assert!(a == render_lit(&model, camera, [128, 128], light).unwrap());
        let p = &a[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3];
        assert!(
            p[0].abs_diff(188) <= 2 && p[1].abs_diff(137) <= 2,
            "full-key sorted emission: {p:?}"
        );
    }
    #[test]
    #[ignore = "requires GPU"]
    fn expanded_material_vertices_respect_device_buffer_limits_before_upload() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
        let descriptor = wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits {
                max_buffer_size: 1024,
                ..Default::default()
            },
            ..Default::default()
        };
        let (device, _) = pollster::block_on(adapter.request_device(&descriptor)).unwrap();
        let mut model = textured_model();
        let vertex = model.meshes[0][0].vertices[0].clone();
        model.meshes[0][0].vertices.resize(20, vertex);
        assert!(
            Scene::new(&device, &model, [128, 128])
                .err()
                .unwrap()
                .to_string()
                .contains("geometry exceeds budget")
        );
    }
    #[test]
    #[ignore = "requires GPU"]
    fn metallic_roughness_pixels_match_independent_normal_incidence_brdf() {
        let mut model = textured_model();
        model.meshes[0][0].texture = None;
        for v in &mut model.meshes[0][0].vertices {
            v.normal = [0., 0., 1.];
            v.color = [0.5, 0.25, 0.125, 1.];
        }
        let camera = glam::camera::rh::proj::directx::orthographic(-2., 2., -2., 2., 0.1, 10.)
            * glam::camera::rh::view::look_at_mat4(Vec3::new(0., 0., 4.), Vec3::ZERO, Vec3::Y);
        let light = Light {
            direction: Vec3::Z,
            strength: 1.,
            ambient: 0.,
            brightness: 1.,
            pbr: true,
            surface: Default::default(),
            metric: Vec3::ONE,
        };
        for (metallic, roughness) in [(0., 1.), (1., 1.), (0.5, 0.7), (1., 0.5), (0., 0.5)] {
            model.meshes[0][0].metallic = metallic;
            model.meshes[0][0].roughness = roughness;
            let frame = render_lit(&model, camera, [128, 128], light).unwrap();
            let sample = &frame[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3];
            for (channel, base) in [0.5, 0.25, 0.125].into_iter().enumerate() {
                let r = roughness as f64;
                let m = metallic as f64;
                let specular = 1. / (4. * std::f64::consts::PI * r.powi(4));
                let linear = (1. - m) * 0.96 * base / std::f64::consts::PI
                    + ((1. - m) * 0.04 + m * base) * specular;
                let expected = (255. * (1.055 * linear.powf(1. / 2.4) - 0.055)).round() as u8;
                assert!(
                    sample[channel].abs_diff(expected) <= 2,
                    "metal {metallic} rough {roughness}: {sample:?} vs channel {channel}={expected}"
                );
            }
        }
    }
    #[test]
    #[ignore = "requires GPU"]
    fn pbr_perspective_highlights_emission_unlit_and_alpha_remain_correct() {
        let mut model = textured_model();
        model.meshes[0][0].texture = None;
        model.meshes[0][0].metallic = 1.;
        model.meshes[0][0].roughness = 0.6;
        for v in &mut model.meshes[0][0].vertices {
            v.normal = [0., 0., 1.];
            v.color = [0.5, 0.25, 0.125, 1.];
        }
        let light = Light {
            direction: Vec3::Z,
            strength: 1.,
            ambient: 0.,
            brightness: 1.,
            pbr: true,
            surface: Default::default(),
            metric: Vec3::ONE,
        };
        let mut samples = Vec::new();
        for eye in [Vec3::new(0., 0., 4.), Vec3::new(3., 0., 4.)] {
            let camera = view_projection(eye, Vec3::ZERO, 1., 0.1, 10.).unwrap();
            let frame = render_lit(&model, camera, [128, 128], light).unwrap();
            let sample = &frame[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3];
            samples.push(sample[0]);
            // Independently intersect the sampled pixel's unprojected ray with the z=0 plane.
            let inverse = camera.as_dmat4().inverse();
            let x = 2. * 64.5 / 128. - 1.;
            let y = 1. - 2. * 75.5 / 128.;
            let near = inverse * glam::DVec4::new(x, y, 0., 1.);
            let far = inverse * glam::DVec4::new(x, y, 1., 1.);
            let near = near.truncate() / near.w;
            let far = far.truncate() / far.w;
            let point = near + (far - near) * (-near.z / (far.z - near.z));
            let cos = (eye.as_dvec3() - point).normalize().z;
            let half_cos = ((1. + cos) / 2.).sqrt();
            let a2 = 0.6f64.powi(4);
            let d = a2 / (std::f64::consts::PI * (((1. + cos) / 2.) * (a2 - 1.) + 1.).powi(2));
            let visibility = 0.5 / (cos + (a2 + (1. - a2) * cos * cos).sqrt());
            for (channel, base) in [0.5, 0.25, 0.125].into_iter().enumerate() {
                let linear = (base + (1. - base) * (1. - half_cos).powi(5)) * d * visibility;
                let expected = (255. * (1.055 * linear.powf(1. / 2.4) - 0.055)).round() as u8;
                assert!(
                    sample[channel].abs_diff(expected) <= 3,
                    "perspective {eye:?}: {sample:?} vs {expected}"
                );
            }
            if eye.x > 0. {
                image::save_buffer(
                    std::env::temp_dir().join("omv_model_pbr.png"),
                    &frame,
                    128,
                    128,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
        assert!(
            samples[0].abs_diff(samples[1]) > 20,
            "highlights must follow the view: {samples:?}"
        );
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        model.meshes[0][0].emissive = [0.25, 0.125, 0.];
        let black = Light {
            strength: 0.,
            ambient: 0.,
            ..light
        };
        let emission = render_lit(&model, camera, [128, 128], black).unwrap();
        assert!(emission[(75 * 128 + 64) * 4].abs_diff(137) <= 2);
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Mask { cutoff: 0.5 };
        for v in &mut model.meshes[0][0].vertices {
            v.color[3] = 0.;
        }
        let hole = render_lit(&model, camera, [128, 128], light).unwrap();
        assert!(hole[(75 * 128 + 64) * 4] < 20);
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Blend;
        for v in &mut model.meshes[0][0].vertices {
            v.color[3] = 0.5;
        }
        let blended = render_lit(&model, camera, [128, 128], black).unwrap();
        assert!(blended[(75 * 128 + 64) * 4].abs_diff(100) <= 2);
        model.meshes[0][0].unlit = true;
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Opaque;
        let unlit = render_lit(&model, camera, [128, 128], black).unwrap();
        assert!(unlit[(75 * 128 + 64) * 4].abs_diff(188) <= 2);
        model.meshes[0][0].unlit = false;
        model.meshes[0][0].roughness = 0.;
        model.meshes[0][0].emissive = [0.; 3];
        assert!(render_lit(&model, camera, [128, 128], light).is_ok());
    }
    #[test]
    #[ignore = "requires GPU"]
    fn curved_metal_material_has_a_bounded_view_dependent_highlight() {
        let mut model = textured_model();
        model.images.clear();
        model.textures.clear();
        let part = &mut model.meshes[0][0];
        part.texture = None;
        part.metallic = 1.;
        part.roughness = 0.2;
        let mut vertex = part.vertices[0].clone();
        vertex.color = [0.65, 0.3, 0.08, 1.];
        part.vertices.clear();
        part.indices.clear();
        for ring in 0..=24 {
            let theta = std::f32::consts::PI * ring as f32 / 24.;
            for segment in 0..=48 {
                let phi = std::f32::consts::TAU * segment as f32 / 48.;
                vertex.position = [
                    theta.sin() * phi.cos(),
                    theta.cos(),
                    theta.sin() * phi.sin(),
                ];
                vertex.normal = vertex.position;
                part.vertices.push(vertex.clone());
            }
        }
        for ring in 0..24 {
            for segment in 0..48 {
                let a = ring * 49 + segment;
                let b = a + 1;
                let c = a + 49;
                let d = c + 1;
                part.indices.extend([a, b, c, b, d, c]);
            }
        }
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let light = Light {
            direction: Vec3::new(1., 1., 3.).normalize(),
            strength: 1.,
            ambient: 0.025,
            brightness: 1.,
            pbr: true,
            surface: Default::default(),
            metric: Vec3::ONE,
        };
        let frame = render_lit(&model, camera, [256, 256], light).unwrap();
        let highlights = frame
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 230)
            .count();
        let gold = frame
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > p[1].saturating_add(15) && p[1] > p[2].saturating_add(10))
            .count();
        assert!(
            highlights > 10 && highlights < 3000,
            "localized highlight: {highlights}"
        );
        assert!(
            gold > 1000,
            "curved metallic body must remain visible: {gold}"
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_pbr_sphere.png"),
            &frame,
            256,
            256,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU"]
    fn directional_light_uses_normals_ambient_brightness_and_unlit_flags() {
        let mut model = textured_model();
        model.meshes[0][0].texture = None;
        model.meshes[0][0].double_sided = true;
        for v in &mut model.meshes[0][0].vertices {
            v.color = [0.5, 0.5, 0.5, 1.];
            v.normal = [0., 0., 1.];
        }
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let light = crate::model_light::Light {
            direction: Vec3::Z,
            strength: 0.5,
            ambient: 0.25,
            brightness: 1.,
            pbr: false,
            surface: Default::default(),
            metric: Vec3::ONE,
        };
        let front = render_lit(&model, camera, [128, 128], light).unwrap();
        let sample = |p: &[u8]| p[(75 * 128 + 64) * 4];
        assert!(
            sample(&front).abs_diff(165) <= 2,
            "linear 0.5 * 0.75: {}",
            sample(&front)
        );
        let dark = render_lit(
            &model,
            camera,
            [128, 128],
            crate::model_light::Light {
                direction: Vec3::NEG_Z,
                ..light
            },
        )
        .unwrap();
        assert!(
            sample(&dark).abs_diff(99) <= 2,
            "ambient only: {}",
            sample(&dark)
        );
        model.meshes[0][0].unlit = true;
        let unlit = render_lit(
            &model,
            camera,
            [128, 128],
            crate::model_light::Light {
                brightness: 0.5,
                ..light
            },
        )
        .unwrap();
        assert!(
            sample(&unlit).abs_diff(137) <= 2,
            "unlit times brightness: {}",
            sample(&unlit)
        );
    }
    #[test]
    #[ignore = "requires GPU"]
    fn lighting_normals_follow_inverse_transpose_reflections_and_back_faces() {
        let mut model = textured_model();
        model.meshes[0][0].texture = None;
        model.meshes[0][0].double_sided = true;
        for v in &mut model.meshes[0][0].vertices {
            v.color = [0.5, 0.5, 0.5, 1.];
            v.normal = Vec3::new(1., 0., 1.).normalize().to_array();
        }
        model.instances[0].world = Mat4::from_scale(Vec3::new(2., 1., 1.));
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let light = Light {
            direction: Vec3::X,
            strength: 1.,
            ambient: 0.,
            brightness: 1.,
            pbr: false,
            surface: Default::default(),
            metric: Vec3::ONE,
        };
        let scaled = render_lit(&model, camera, [128, 128], light).unwrap();
        let sample = |p: &[u8]| p[(75 * 128 + 64) * 4];
        // Inverse-transpose normal is normalize(0.5,0,1), not normalize(2,0,1).
        let linear = 0.5f32 / 5f32.sqrt();
        let expected = (255. * (1.055 * linear.powf(1. / 2.4) - 0.055)).round() as u8;
        assert!(
            sample(&scaled).abs_diff(expected) <= 2,
            "normal matrix: {} vs {expected}",
            sample(&scaled)
        );
        model.instances[0].world = Mat4::from_scale(Vec3::new(-2., 1., 1.));
        let reflected = render_lit(&model, camera, [128, 128], light).unwrap();
        assert_eq!(sample(&reflected), 0);
        model.instances[0].world = Mat4::IDENTITY;
        for v in &mut model.meshes[0][0].vertices {
            v.normal = Vec3::Z.to_array();
        }
        let back_camera =
            view_projection(Vec3::new(0., 0., -4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let back = render_lit(
            &model,
            back_camera,
            [128, 128],
            Light {
                direction: Vec3::NEG_Z,
                ..light
            },
        )
        .unwrap();
        assert!(
            sample(&back).abs_diff(188) <= 2,
            "double-sided back normal: {}",
            sample(&back)
        );
        model.meshes[0][0].double_sided = false;
        assert!(sample(&render_lit(&model, back_camera, [128, 128], light).unwrap()) < 20);
    }
    #[test]
    #[ignore = "requires GPU"]
    fn imported_uv_transforms_match_independently_baked_coordinates() {
        use serde_json::json;
        let camera = view_projection(Vec3::new(0.5, 0.25, 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        for mode in ["OPAQUE", "MASK", "BLEND"] {
            let (mut json, bytes) = crate::model_texture::fixture();
            json["nodes"] = json!([{"mesh":0}]);
            json["scenes"][0]["nodes"] = json!([0]);
            json["samplers"][0]["magFilter"] = json!(9729);
            json["samplers"][0]["minFilter"] = json!(9729);
            json["materials"][0]["alphaMode"] = json!(mode);
            json["materials"][0]["pbrMetallicRoughness"]["baseColorFactor"] =
                json!([1, 1, 1, 0.75]);
            json["extensionsUsed"] = json!(["KHR_texture_transform"]);
            json["extensionsRequired"] = json!(["KHR_texture_transform"]);
            let uv = json["meshes"][0]["primitives"][0]["attributes"]
                .as_object_mut()
                .unwrap()
                .remove("TEXCOORD_0")
                .unwrap();
            json["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_1"] = uv;
            json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["extensions"] = json!({"KHR_texture_transform":{"texCoord":1,"offset":[1,0],"rotation":std::f64::consts::FRAC_PI_2}});
            let model = crate::model_asset::load_bytes(
                &crate::model_asset::tests::glb(json.clone(), bytes.clone()),
                None,
            )
            .unwrap();
            json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]
                .as_object_mut()
                .unwrap()
                .remove("extensions");
            json["materials"][0]["pbrMetallicRoughness"]["baseColorTexture"]["texCoord"] = json!(1);
            json.as_object_mut().unwrap().remove("extensionsRequired");
            json.as_object_mut().unwrap().remove("extensionsUsed");
            let original = crate::model_asset::load_bytes(
                &crate::model_asset::tests::glb(json.clone(), bytes.clone()),
                None,
            )
            .unwrap();
            let mut baked = bytes;
            // Independent 90-degree mapping: (u,v) -> (1-v,u).
            for (i, uv) in [[1f32, 0.], [1., 1.], [0., 0.5]].into_iter().enumerate() {
                for axis in 0..2 {
                    baked[44 + i * 8 + axis * 4..48 + i * 8 + axis * 4]
                        .copy_from_slice(&uv[axis].to_le_bytes());
                }
            }
            let expected =
                crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, baked), None)
                    .unwrap();
            let frame = render(&model, camera, [128, 128]).unwrap();
            let reference = render(&expected, camera, [128, 128]).unwrap();
            let unchanged = render(&original, camera, [128, 128]).unwrap();
            assert!(
                frame
                    .iter()
                    .zip(&unchanged)
                    .filter(|(a, b)| a.abs_diff(**b) > 20)
                    .count()
                    > 100,
                "{mode} transform must visibly change output"
            );
            assert!(
                frame
                    .iter()
                    .zip(&reference)
                    .all(|(a, b)| a.abs_diff(*b) <= 2),
                "{mode} transformed pixels differ from baked UVs"
            );
            if mode == "OPAQUE" {
                image::save_buffer(
                    std::env::temp_dir().join("omv_model_uv_transform.png"),
                    &frame,
                    128,
                    128,
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
        }
    }
    #[test]
    #[ignore = "requires GPU"]
    fn blended_triangles_sort_before_linear_premultiplied_compositing() {
        let mut model = textured_model();
        model.meshes[0][0].texture = None;
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Blend;
        for vertex in &mut model.meshes[0][0].vertices {
            vertex.color = [1., 0., 0., 0.5];
        }
        let mut far = model.meshes[0][0].clone();
        for vertex in &mut far.vertices {
            vertex.position[2] = -0.5;
            vertex.color = [0., 1., 0., 0.5];
        }
        model.meshes[0].push(far);
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let pixels = render(&model, camera, [128, 128]).unwrap();
        model.meshes[0].reverse();
        let reversed = render(&model, camera, [128, 128]).unwrap();
        assert!(pixels == reversed);
        let pixel = &pixels[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3];
        assert!(
            pixel[0].abs_diff(188) <= 2 && pixel[1].abs_diff(137) <= 2 && pixel[2] < 20,
            "linear over: {pixel:?}"
        );
    }
    #[test]
    #[ignore = "requires GPU"]
    fn blended_texture_alpha_multiplies_vertex_alpha_and_keeps_opaque_depth() {
        let mut model = textured_model();
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Blend;
        for vertex in &mut model.meshes[0][0].vertices {
            vertex.uv = [0.25, 0.25];
            vertex.color = [1., 1., 1., 0.5];
        }
        let mut data = model.images[&0].rgba.to_vec();
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel[3] = 128;
        }
        model.images.get_mut(&0).unwrap().rgba = data.into();
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let pixels = render(&model, camera, [128, 128]).unwrap();
        let pixel = &pixels[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3];
        assert!(
            pixel[0].abs_diff(138) <= 2 && pixel[1] < 20 && pixel[2] < 30,
            "texture times vertex alpha: {pixel:?}"
        );
        let mut front = model.meshes[0][0].clone();
        front.texture = None;
        front.alpha = crate::model_asset::AlphaMode::Opaque;
        for vertex in &mut front.vertices {
            vertex.position[2] = 0.5;
            vertex.color = [0., 0., 1., 1.];
        }
        model.meshes[0].push(front);
        let occluded = render(&model, camera, [128, 128]).unwrap();
        assert_eq!(
            &occluded[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3],
            &[0, 0, 255]
        );
    }
    #[test]
    #[ignore = "requires GPU"]
    fn cutout_alpha_discards_color_and_depth_without_changing_opaque_materials() {
        use base64::Engine as _;
        let (mut json, bytes) = crate::model_texture::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        json["materials"][0]["alphaMode"] = serde_json::json!("MASK");
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_raw(
            2,
            2,
            vec![
                255, 0, 0, 0, 0, 255, 0, 255, 0, 0, 255, 128, 255, 255, 0, 255,
            ],
        )
        .unwrap()
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
        json["images"][0]["uri"] = serde_json::json!(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(png.into_inner())
        ));
        let mut model =
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap();
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let pixels = render(&model, camera, [128, 128]).unwrap();
        let at = |pixels: &[u8], x: usize, y: usize| {
            <[u8; 4]>::try_from(&pixels[(y * 128 + x) * 4..(y * 128 + x) * 4 + 4]).unwrap()
        };
        assert!(
            at(&pixels, 45, 85)[0] < 30,
            "texture alpha zero must leave a hole"
        );
        assert!(at(&pixels, 82, 85)[1] > 240);
        assert!(at(&pixels, 60, 57)[2] > 240);
        let canonical =
            crate::model_asset::load_bytes(&crate::model_asset::pack(&model).unwrap(), None)
                .unwrap();
        assert!(pixels == render(&canonical, camera, [128, 128]).unwrap());
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Opaque;
        let opaque = render(&model, camera, [128, 128]).unwrap();
        assert!(at(&opaque, 45, 85)[0] > 240);
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Mask { cutoff: 0.6 };
        let higher = render(&model, camera, [128, 128]).unwrap();
        assert!(at(&higher, 60, 57)[2] < 50);
        assert!(at(&higher, 82, 85)[1] > 240);
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Mask { cutoff: 0. };
        assert!(opaque == render(&model, camera, [128, 128]).unwrap());
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Mask { cutoff: 1.1 };
        let none = render(&model, camera, [128, 128]).unwrap();
        assert!(
            none.as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[0] < 30 && p[1] < 30 && p[2] < 50)
        );
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Mask { cutoff: 0.5 };
        for vertex in &mut model.meshes[0][0].vertices {
            vertex.color[3] = 0.5;
        }
        let multiplied = render(&model, camera, [128, 128]).unwrap();
        assert!(
            at(&multiplied, 82, 85)[1] > 240,
            "alpha exactly at cutoff survives"
        );
        assert!(at(&multiplied, 60, 57)[2] < 50);
        let mut rear = model.meshes[0][0].clone();
        rear.texture = Some(1);
        model.images.insert(
            1,
            crate::model_texture::Image {
                encoded: std::sync::Arc::from([]),
                rgba: std::sync::Arc::from([255; 4]),
                size: [1, 1],
                mime: "image/png",
            },
        );
        let mut rear_texture = model.textures[&0].clone();
        rear_texture.image = 1;
        model.textures.insert(1, rear_texture);
        rear.alpha = crate::model_asset::AlphaMode::Opaque;
        for vertex in &mut rear.vertices {
            vertex.position[2] = -0.5;
            vertex.color = [1., 0., 1., 1.];
        }
        model.meshes[0].push(rear);
        let with_rear = render(&model, camera, [128, 128]).unwrap();
        assert!(
            at(&with_rear, 45, 85)[0] > 240 && at(&with_rear, 45, 85)[2] > 240,
            "discarded front pixels must not occlude rear geometry"
        );
        assert!(at(&with_rear, 82, 85)[1] > 240);
        image::save_buffer(
            std::env::temp_dir().join("omv_model_cutout.png"),
            &with_rear,
            128,
            128,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU"]
    fn untextured_masks_interpolate_vertex_alpha_and_reject_invalid_cutoff() {
        let mut model = textured_model();
        let primitive = &mut model.meshes[0][0];
        primitive.texture = None;
        primitive.alpha = crate::model_asset::AlphaMode::Mask { cutoff: 0.5 };
        for (index, vertex) in primitive.vertices.iter_mut().enumerate() {
            vertex.color = [1., 0., 0., if index == 2 { 1. } else { 0. }];
        }
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let pixels = render(&model, camera, [128, 128]).unwrap();
        assert!(pixels[(40 * 128 + 64) * 4] > 240);
        assert!(pixels[(85 * 128 + 64) * 4] < 30);
        model.meshes[0][0].alpha = crate::model_asset::AlphaMode::Mask { cutoff: f32::NAN };
        assert!(
            render(&model, camera, [128, 128])
                .unwrap_err()
                .to_string()
                .contains("alpha cutoff")
        );
    }
    #[test]
    #[ignore = "requires GPU"]
    fn texture_samplers_color_transfer_and_opaque_alpha_match_gltf() {
        use gltf::texture::{MagFilter, MinFilter as F, WrappingMode as W};
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let center = |pixels: Vec<u8>| {
            <[u8; 4]>::try_from(&pixels[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 4]).unwrap()
        };
        for mode in [W::Repeat, W::ClampToEdge, W::MirroredRepeat] {
            for (uv, expected) in [
                (
                    [1.2, 0.25],
                    if mode == W::Repeat {
                        [255, 0, 0]
                    } else {
                        [0, 255, 0]
                    },
                ),
                (
                    [1.7, 0.25],
                    if mode == W::MirroredRepeat {
                        [255, 0, 0]
                    } else {
                        [0, 255, 0]
                    },
                ),
                (
                    [0.25, 1.2],
                    if mode == W::Repeat {
                        [255, 0, 0]
                    } else {
                        [0, 0, 255]
                    },
                ),
                (
                    [0.25, 1.7],
                    if mode == W::MirroredRepeat {
                        [255, 0, 0]
                    } else {
                        [0, 0, 255]
                    },
                ),
            ] {
                let mut model = textured_model();
                for vertex in &mut model.meshes[0][0].vertices {
                    vertex.uv = uv;
                }
                let texture = model.textures.get_mut(&0).unwrap();
                texture.wrap_s = mode;
                texture.wrap_t = mode;
                texture.mag = MagFilter::Nearest;
                let pixel = center(render(&model, camera, [128, 128]).unwrap());
                assert_eq!(&pixel[..3], &expected, "wrap {mode:?} uv{uv:?}");
            }
        }
        let mut model = textured_model();
        for vertex in &mut model.meshes[0][0].vertices {
            vertex.uv = [0.5, 0.5];
        }
        model.textures.get_mut(&0).unwrap().mag = MagFilter::Linear;
        let pixel = center(render(&model, camera, [128, 128]).unwrap());
        for (a, b) in pixel[..3].iter().zip([188u8, 188, 137]) {
            assert!(a.abs_diff(b) <= 2);
        }
        for filter in [
            F::Nearest,
            F::Linear,
            F::NearestMipmapNearest,
            F::LinearMipmapNearest,
            F::NearestMipmapLinear,
            F::LinearMipmapLinear,
        ] {
            let mut model = textured_model();
            for vertex in &mut model.meshes[0][0].vertices {
                for uv in &mut vertex.uv {
                    *uv = *uv * 200. + 0.137;
                }
            }
            let texture = model.textures.get_mut(&0).unwrap();
            texture.min = filter;
            texture.wrap_s = W::Repeat;
            texture.wrap_t = W::Repeat;
            let pixel = center(render(&model, camera, [128, 128]).unwrap());
            if filter == F::Nearest {
                assert!(
                    [[255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]]
                        .contains(&[pixel[0], pixel[1], pixel[2]])
                );
            } else if filter == F::Linear {
                let uv = [
                    ((64.5 / 128. * 2. - 1.) * 4. / camera.x_axis.x as f64 + 1.) * 0.5 * 200.
                        + 0.137,
                    ((1. - 75.5 / 128. * 2.) * 4. / camera.y_axis.y as f64 + 1.) * 0.5 * 200.
                        + 0.137,
                ];
                let at = [uv[0] * 2. - 0.5, uv[1] * 2. - 0.5];
                let fraction = [at[0] - at[0].floor(), at[1] - at[1].floor()];
                let mut expected = [0f64; 3];
                for y in 0..2 {
                    for x in 0..2 {
                        let cell = [
                            (at[0].floor() as i32 + x).rem_euclid(2),
                            (at[1].floor() as i32 + y).rem_euclid(2),
                        ];
                        let color = match cell {
                            [0, 0] => [1., 0., 0.],
                            [1, 0] => [0., 1., 0.],
                            [0, 1] => [0., 0., 1.],
                            _ => [1., 1., 0.],
                        };
                        let weight = if x == 0 {
                            1. - fraction[0]
                        } else {
                            fraction[0]
                        } * if y == 0 {
                            1. - fraction[1]
                        } else {
                            fraction[1]
                        };
                        for channel in 0..3 {
                            expected[channel] += color[channel] * weight;
                        }
                    }
                }
                for (actual, linear) in pixel[..3].iter().zip(expected) {
                    let expected = ((if linear <= 0.0031308 {
                        12.92 * linear
                    } else {
                        1.055 * linear.powf(1. / 2.4) - 0.055
                    }) * 255.)
                        .round() as u8;
                    assert!(
                        actual.abs_diff(expected) <= 2,
                        "linear minification {pixel:?} expected{expected}"
                    );
                }
            } else {
                for (a, b) in pixel[..3].iter().zip([188u8, 188, 137]) {
                    assert!(a.abs_diff(b) <= 2, "min filter {filter:?}: {pixel:?}");
                }
            }
        }
        let mut model = textured_model();
        let image = model.images.get_mut(&0).unwrap();
        image.rgba = [128, 128, 128, 0].repeat(4).into();
        for vertex in &mut model.meshes[0][0].vertices {
            vertex.uv = [0.25, 0.25];
            vertex.color = [0.5, 0.5, 0.5, 0.];
        }
        let pixel = center(render(&model, camera, [128, 128]).unwrap());
        assert_eq!(pixel[3], 255);
        assert!(
            pixel[..3].iter().all(|value| value.abs_diff(92) <= 2),
            "sRGB decode and linear factor: {pixel:?}"
        );
    }
    #[test]
    #[ignore = "requires GPU"]
    fn fractional_mip_lod_distinguishes_nearest_and_linear_level_selection() {
        use gltf::texture::{MinFilter as F, WrappingMode as W};
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let width = camera.x_axis.x as f64 * 32.;
        let scale = width / 4. * 2f64.powf(1.4);
        let center_uv = [
            ((64.5 / 128. * 2. - 1.) * 4. / camera.x_axis.x as f64 + 1.) * 0.5,
            ((1. - 75.5 / 128. * 2.) * 4. / camera.y_axis.y as f64 + 1.) * 0.5,
        ];
        for filter in [
            F::NearestMipmapNearest,
            F::LinearMipmapNearest,
            F::NearestMipmapLinear,
            F::LinearMipmapLinear,
        ] {
            let mut model = textured_model();
            let image = model.images.get_mut(&0).unwrap();
            image.size = [4, 4];
            let mut rgba = Vec::new();
            for y in 0..4 {
                for x in 0..4 {
                    rgba.extend(match (x / 2, y / 2) {
                        (0, 0) => [255, 0, 0, 255],
                        (1, 0) => [0, 255, 0, 255],
                        (0, 1) => [0, 0, 255, 255],
                        _ => [255, 255, 0, 255],
                    });
                }
            }
            image.rgba = rgba.into();
            for vertex in &mut model.meshes[0][0].vertices {
                for (axis, center) in center_uv.iter().enumerate() {
                    vertex.uv[axis] =
                        (vertex.uv[axis] as f64 * scale + 0.25 - center * scale) as f32;
                }
            }
            let texture = model.textures.get_mut(&0).unwrap();
            texture.min = filter;
            texture.wrap_s = W::Repeat;
            texture.wrap_t = W::Repeat;
            let pixels = render(&model, camera, [128, 128]).unwrap();
            let pixel = &pixels[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3];
            let expected = if matches!(filter, F::NearestMipmapNearest | F::LinearMipmapNearest) {
                [255u8, 0, 0]
            } else {
                [231, 124, 89]
            };
            assert!(
                // A single 8-bit filtering step in linear light encodes to
                // 13 sRGB levels near black on D3D.
                pixel.iter().zip(expected).all(|(&a, b)| {
                    let tolerance = if b == 0 && filter == F::LinearMipmapNearest { 13 } else { 3 };
                    a.abs_diff(b) <= tolerance
                }),
                "fractional LOD {filter:?}: {pixel:?}"
            );
        }
    }
    #[test]
    #[ignore = "requires GPU"]
    fn jpeg_texels_roundtrip_through_srgb_sampling() {
        use base64::Engine as _;
        let (mut json, bytes) = crate::model_texture::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        let mut jpeg = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(2, 2, image::Rgb([128, 64, 32]))
            .write_to(&mut jpeg, image::ImageFormat::Jpeg)
            .unwrap();
        json["images"][0]["uri"] = serde_json::json!(format!(
            "data:image/jpeg;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(jpeg.into_inner())
        ));
        let model =
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap();
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let pixels = render(&model, camera, [128, 128]).unwrap();
        let pixel = &pixels[(75 * 128 + 64) * 4..(75 * 128 + 64) * 4 + 3];
        assert!(
            pixel
                .iter()
                .zip(&model.images[&0].rgba[..3])
                .all(|(a, b)| a.abs_diff(*b) <= 1)
        );
    }
    #[test]
    #[ignore = "requires GPU"]
    fn primitive_material_bindings_share_native_images_without_cross_talk() {
        use gltf::texture::WrappingMode as W;
        let mut model = textured_model();
        let mut right = model.meshes[0][0].clone();
        for vertex in &mut model.meshes[0][0].vertices {
            vertex.position[0] = vertex.position[0] * 0.6 - 0.8;
            vertex.position[1] *= 0.6;
            vertex.uv = [1.2, 0.25];
        }
        for vertex in &mut right.vertices {
            vertex.position[0] = vertex.position[0] * 0.6 + 0.8;
            vertex.position[1] *= 0.6;
            vertex.uv = [1.2, 0.25];
        }
        model.textures.get_mut(&0).unwrap().wrap_s = W::Repeat;
        let mut second = model.textures[&0].clone();
        second.wrap_s = W::ClampToEdge;
        model.textures.insert(1, second);
        right.texture = Some(1);
        model.meshes[0].push(right);
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let pixels = render(&model, camera, [128, 128]).unwrap();
        let at = |x: usize| &pixels[(75 * 128 + x) * 4..(75 * 128 + x) * 4 + 3];
        assert_eq!(at(34), [255, 0, 0]);
        assert_eq!(at(94), [0, 255, 0]);
    }
    #[test]
    #[ignore = "requires GPU"]
    fn patterned_base_color_textures_render_and_survive_packing() {
        let (mut json, bytes) = crate::model_texture::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        let model =
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap();
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let pixels = render(&model, camera, [128, 128]).unwrap();
        let at = |x: usize, y: usize| &pixels[(y * 128 + x) * 4..(y * 128 + x) * 4 + 3];
        assert!(at(45, 85)[0] > 240 && at(45, 85)[1] < 10);
        assert!(at(82, 85)[1] > 240 && at(82, 85)[0] < 10);
        assert!(at(60, 57)[2] > 240 && at(60, 57)[0] < 10);
        assert!(at(68, 57)[0] > 240 && at(68, 57)[1] > 240 && at(68, 57)[2] < 10);
        let packed = crate::model_asset::pack(&model).unwrap();
        let loaded = crate::model_asset::load_bytes(&packed, None).unwrap();
        assert!(pixels == render(&loaded, camera, [128, 128]).unwrap());
        image::save_buffer(
            std::env::temp_dir().join("omv_model_texture.png"),
            &pixels,
            128,
            128,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU"]
    fn material_face_visibility_and_mirrored_instances_follow_gltf() {
        let (mut json, bytes) = crate::model_asset::tests::fixture();
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0]);
        json["materials"] =
            serde_json::json!([{"pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]}}]);
        json["meshes"][0]["primitives"][0]["material"] = serde_json::json!(0);
        let load = |json: serde_json::Value| {
            crate::model_asset::load_bytes(
                &crate::model_asset::tests::glb(json, bytes.clone()),
                None,
            )
            .unwrap()
        };
        let model = load(json.clone());
        let front = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let back = view_projection(Vec3::new(0., 0., -4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let red = |pixels: &[u8]| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 240 && p[1] < 10)
                .count()
        };
        let front_pixels = render(&model, front, [128, 128]).unwrap();
        assert!(red(&front_pixels) > 500);
        assert_eq!(
            red(&render(&model, back, [128, 128]).unwrap()),
            0,
            "default material must reject back faces"
        );
        json["materials"][0]["doubleSided"] = serde_json::json!(true);
        let double = load(json.clone());
        assert!(red(&render(&double, back, [128, 128]).unwrap()) > 500);
        json["materials"][0]["doubleSided"] = serde_json::json!(false);
        json["nodes"][0]["scale"] = serde_json::json!([-1, 1, 1]);
        let mirrored = load(json.clone());
        assert!(red(&render(&mirrored, front, [128, 128]).unwrap()) > 500);
        assert_eq!(red(&render(&mirrored, back, [128, 128]).unwrap()), 0);
        json["nodes"] =
            serde_json::json!([{"scale":[-1,1,1],"children":[1]},{"mesh":0,"scale":[-1,1,1]}]);
        let nested = load(json.clone());
        assert!(front_pixels == render(&nested, front, [128, 128]).unwrap());
        let canonical =
            crate::model_asset::load_bytes(&crate::model_asset::pack(&mirrored).unwrap(), None)
                .unwrap();
        assert!(
            render(&mirrored, front, [128, 128]).unwrap()
                == render(&canonical, front, [128, 128]).unwrap()
        );
        json["nodes"] = serde_json::json!([{"mesh":0,"scale":[1,1,-1]}]);
        let mirrored_z = load(json.clone());
        assert_eq!(red(&render(&mirrored_z, front, [128, 128]).unwrap()), 0);
        assert!(red(&render(&mirrored_z, back, [128, 128]).unwrap()) > 500);
        json["nodes"] = serde_json::json!([{"mesh":0}]);
        json["materials"] = serde_json::json!([{"pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]}},{"doubleSided":true,"pbrMetallicRoughness":{"baseColorFactor":[0,1,0,1]}}]);
        let mut double_primitive = json["meshes"][0]["primitives"][0].clone();
        double_primitive["material"] = serde_json::json!(1);
        json["meshes"][0]["primitives"]
            .as_array_mut()
            .unwrap()
            .push(double_primitive);
        let mixed = load(json);
        let mixed_back = render(&mixed, back, [128, 128]).unwrap();
        assert_eq!(red(&mixed_back), 0);
        assert!(
            mixed_back
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[1] > 240 && p[0] < 10)
                .count()
                > 500
        );
        image::save_buffer(
            std::env::temp_dir().join("omv_model_material_faces.png"),
            &mixed_back,
            128,
            128,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    #[test]
    #[ignore = "requires GPU"]
    fn depth_is_independent_of_draw_order_and_camera_orbit() {
        let (mut json, bytes) = crate::model_asset::tests::fixture();
        json["materials"] = serde_json::json!([{"pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]}},{"pbrMetallicRoughness":{"baseColorFactor":[0,1,0,1]}}]);
        json["meshes"][0]["primitives"][0]["material"] = serde_json::json!(0);
        let mut second = json["meshes"][0].clone();
        second["primitives"][0]["material"] = serde_json::json!(1);
        json["meshes"].as_array_mut().unwrap().push(second);
        json["nodes"] = serde_json::json!([{"mesh":0,"translation":[0,0,-1]},{"mesh":1}]);
        json["scenes"][0]["nodes"] = serde_json::json!([0, 1]);
        let mut model =
            crate::model_asset::load_bytes(&crate::model_asset::tests::glb(json, bytes), None)
                .unwrap();
        for eye in [Vec3::new(0., 0., 4.), Vec3::new(1.5, 0.5, 4.)] {
            let camera = view_projection(eye, Vec3::ZERO, 1., 0.1, 10.).unwrap();
            let pixels = render(&model, camera, [128, 128]).unwrap();
            let packed = crate::model_asset::pack(&model).unwrap();
            let canonical = crate::model_asset::load_bytes(&packed, None).unwrap();
            assert_eq!(pixels, render(&canonical, camera, [128, 128]).unwrap());
            let i = (64 * 128 + 64) * 4;
            assert!(
                pixels[i] < 10 && pixels[i + 1] > 240 && pixels[i + 2] < 10,
                "near green triangle must occlude red triangle"
            );
            model.instances.reverse();
            let reversed = render(&model, camera, [128, 128]).unwrap();
            assert_eq!(pixels, reversed);
            model.instances.reverse();
            image::save_buffer(
                std::env::temp_dir().join("omv_model_depth.png"),
                &pixels,
                128,
                128,
                image::ColorType::Rgba8,
            )
            .unwrap();
        }
        model.instances.truncate(1);
        let camera = view_projection(Vec3::new(0., 0., 4.), Vec3::ZERO, 1., 0.1, 10.).unwrap();
        let red = render(&model, camera, [128, 128]).unwrap();
        let i = (64 * 128 + 64) * 4;
        assert!(
            red[i] > 240 && red[i + 1] < 10,
            "far triangle must also be drawable"
        );
    }
}

#[cfg(test)]
#[path = "model_pose_render_tests.rs"]
pub(crate) mod pose_tests;
