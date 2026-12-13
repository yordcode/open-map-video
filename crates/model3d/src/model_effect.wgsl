struct Out {
    @builtin(position) position: vec4<f32>,
    @location(0) rgba: vec4<f32>,
    @location(1) @interpolate(linear) side: f32,
}

@vertex
fn vs(
    @location(0) clip: vec4<f32>,
    @location(1) rgba: vec4<f32>,
    @location(2) side: f32,
) -> Out {
    return Out(clip, rgba, side);
}

@fragment
fn fs(in: Out) -> @location(0) vec4<f32> {
    let alpha = in.rgba.a * (1.0 - smoothstep(0.20, 1.0, abs(in.side)));
    return vec4<f32>(in.rgba.rgb * alpha, alpha);
}
