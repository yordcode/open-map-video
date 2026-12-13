struct Pick {
    camera: mat4x4<f32>,
    // NDC center and viewport dimensions in physical pixels.
    viewport: vec4<f32>,
    id: u32,
    double_sided: u32,
    opacity: f32,
    steps: u32,
}
@group(0) @binding(0) var<uniform> pick: Pick;
@group(0) @binding(1) var content: texture_2d<f32>;
@group(0) @binding(2) var linear_sampler: sampler;

struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}
@vertex fn vs(@builtin(vertex_index) index: u32, @builtin(instance_index) slice: u32) -> Vertex {
    let uv = array<vec2<f32>,6>(
        vec2(0.,0.), vec2(1.,1.), vec2(1.,0.),
        vec2(0.,0.), vec2(0.,1.), vec2(1.,1.)
    )[index];
    let z = -f32(slice) / f32(max(1u, pick.steps));
    let clip = pick.camera * vec4(uv.x - 0.5, 0.5 - uv.y, z, 1.);
    // Magnify one viewport pixel to fill the target. Perspective interpolation
    // and the texture footprint in physical pixels stay the same.
    return Vertex(vec4((clip.xy - pick.viewport.xy * clip.w) * pick.viewport.zw,clip.zw),uv);
}
@fragment fn fs(in: Vertex, @builtin(front_facing) front: bool) -> @location(0) u32 {
    let alpha = textureSample(content, linear_sampler, in.uv).a * pick.opacity;
    if alpha <= 0. || (!front && pick.double_sided == 0u) { discard; }
    return pick.id;
}
