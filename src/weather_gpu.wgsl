struct WeatherView {
    // The fourth component marks fully spherical projection.
    eye: vec4<f32>,
    viewport_origin: vec4<f32>,
};
@group(0) @binding(0) var<uniform> view_data: WeatherView;
@group(0) @binding(1) var atlas: texture_2d<f32>;
@group(0) @binding(2) var linear_filter: sampler;
@group(0) @binding(3) var ground_depth: texture_depth_2d;

struct WeatherVertex {
    @builtin(position) position: vec4<f32>,
    @location(0) planet: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) rgba: vec4<f32>,
};

@vertex fn vs(
    @location(0) position: vec4<f32>,
    @location(1) planet: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) rgba: vec4<f32>,
) -> WeatherVertex {
    return WeatherVertex(position, planet, uv, rgba);
}

fn check_sphere(v: WeatherVertex) {
    let ray = v.planet - view_data.eye.xyz;
    let t = clamp(-dot(view_data.eye.xyz, ray) / dot(ray, ray), 0., 1.);
    let closest = view_data.eye.xyz + t * ray;
    // Leave a small tolerance for the interpolation of unit-length positions.
    if dot(closest, closest) < 1. - 0.000002 {
        discard;
    }
}

fn sphere(v: WeatherVertex) -> vec4<f32> {
    check_sphere(v);
    return v.rgba * textureSampleLevel(atlas, linear_filter, v.uv, 0.);
}

@fragment fn fs_gamma(v: WeatherVertex) -> @location(0) vec4<f32> {
    return sphere(v);
}

@fragment fn fs_linear(v: WeatherVertex) -> @location(0) vec4<f32> {
    return linear(sphere(v));
}

fn raster_depth(v: WeatherVertex) -> vec4<f32> {
    let pixel = vec2<i32>(v.position.xy - view_data.viewport_origin.xy);
    let depth = textureLoad(ground_depth, pixel, 0);
    // Allow a small tolerance for the tessellated ground.
    if v.position.z > depth + 0.000008 {
        discard;
    }
    if view_data.eye.w > 0. {
        check_sphere(v);
    } else if v.planet.x < 0. {
        discard;
    }
    return v.rgba * textureSampleLevel(atlas, linear_filter, v.uv, 0.);
}

@fragment fn fs_morph_gamma(v: WeatherVertex) -> @location(0) vec4<f32> {
    return raster_depth(v);
}

@fragment fn fs_morph_linear(v: WeatherVertex) -> @location(0) vec4<f32> {
    return linear(raster_depth(v));
}

fn linear(c: vec4<f32>) -> vec4<f32> {
    let rgb = select(
        pow((c.rgb + 0.055) / 1.055, vec3<f32>(2.4)),
        c.rgb / 12.92,
        c.rgb < vec3<f32>(0.04045),
    );
    return vec4<f32>(rgb, c.a);
}
