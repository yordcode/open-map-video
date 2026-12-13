struct Frame { matrix:mat4x4<f32>, height:vec4<f32>, params:vec4<f32> };
@group(0) @binding(0) var<uniform> frame:Frame;
@group(1) @binding(0) var base_color:texture_2d<f32>;
@group(1) @binding(1) var base_sampler:sampler;
struct CastOut { @builtin(position) position:vec4<f32>, @location(0) uv:vec2<f32>, @location(1) @interpolate(flat) cutoff:f32, @location(2) alpha:f32, @location(3) height:f32 };
@vertex fn cast_vs(@location(0) position:vec3<f32>,@location(1) color:vec4<f32>,@location(3) uv:vec2<f32>,@location(4) cutoff:f32)->CastOut {
    let p=vec4<f32>(position,1.);var out:CastOut;out.position=frame.matrix*p;out.uv=uv;out.cutoff=cutoff;out.alpha=color.a;out.height=dot(frame.height,p);return out;
}
@fragment fn cast_fs(in:CastOut)->@location(0) vec4<f32> {
    let alpha=clamp(textureSample(base_color,base_sampler,in.uv).a*in.alpha,0.,1.);
    if in.height<0. {discard;}
    if in.cutoff>=0. && alpha<in.cutoff {discard;}
    let coverage=select(1.,alpha,in.cutoff < -1.5);
    return vec4<f32>(frame.params.x*coverage);
}
struct ContactOut { @builtin(position) position:vec4<f32>, @location(0) uv:vec2<f32> };
@vertex fn contact_vs(@builtin(vertex_index) i:u32)->ContactOut {
    let p=array<vec2<f32>,6>(vec2<f32>(-1.,-1.),vec2<f32>(1.,-1.),vec2<f32>(1.,1.),vec2<f32>(-1.,-1.),vec2<f32>(1.,1.),vec2<f32>(-1.,1.));var out:ContactOut;out.position=frame.matrix*vec4<f32>(p[i].x,0.,p[i].y,1.);out.uv=p[i];return out;
}
@fragment fn contact_fs(in:ContactOut)->@location(0) vec4<f32> {
    let falloff=max(1.-dot(in.uv,in.uv),0.);return vec4<f32>(frame.params.x*falloff*falloff);
}
