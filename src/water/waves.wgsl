struct Settings {
    dimensions:vec4<f32>, // width, height, spacing, elapsed cycles
    shape:vec4<f32>, // width, curvature, chop, foam
    direction:vec4<f32>, // east, south, auto-shore, coast present
    colour:vec4<f32>,
    phase:vec4<f32>,
    channel:vec4<f32>, // river flag, length and cross-stream scales, water tint
    water:vec4<f32>, // water RGB, sun reflection strength
    sun:vec4<f32>, // highlight RGB, glitter strength
    outlet:vec4<f32>, // outlet bearing in radians, soft edge, connected channel flag
};
@group(0) @binding(0) var water_mask:texture_2d<f32>;
@group(0) @binding(1) var linear_filter:sampler;
@group(0) @binding(3) var channel_map:texture_2d<f32>;
@group(0) @binding(2) var<uniform> s:Settings;
struct Vertex { @builtin(position) position:vec4<f32>, @location(0) uv:vec2<f32> };
@vertex fn vs(@location(0) pos:vec4<f32>, @location(1) uv:vec2<f32>) -> Vertex {
    return Vertex(pos,uv);
}
fn river(uv:vec2<f32>,mask:vec4<f32>)->vec4<f32>{
    let f=textureSample(channel_map,linear_filter,uv);
    let unpack=vec2<f32>(65280.,255.)/65535.;
    let longitudinal=dot(f.rg,unpack)*s.channel.y/s.dimensions.z;
    let side=(dot(f.ba,unpack)*2.-1.)*s.channel.z/s.dimensions.z;
    let orientation=select(-1.,1.,s.outlet.z>0.5 || cos(mask.a*6.2831853-s.outlet.x)>=0.);
    let clock=s.dimensions.w*s.direction.w*orientation;
    let drift=longitudinal-clock;
    let cross_stream=side+s.shape.y*(0.21*sin(longitudinal*0.75+s.phase.x)+0.12*sin(drift*1.4+s.phase.y));
    let eddy=s.shape.z*(0.16*sin(cross_stream*6.+drift*1.5+s.phase.z)+0.09*sin(drift*4.3-cross_stream*9.));
    let ripple_phase=drift+0.13*sin(cross_stream*4.3+s.phase.x)+eddy;
    let ripple_aa=clamp(fwidth(ripple_phase),0.01,0.45);
    let ripple=(1.-smoothstep(0.04,0.075+ripple_aa,abs(fract(ripple_phase+0.5)-0.5)))*s.shape.x;
    let filament=cross_stream*2.6+eddy;
    let streak=(1.-smoothstep(0.035,0.08+clamp(fwidth(filament),0.01,0.42),abs(fract(filament+0.5)-0.5)))*smoothstep(-0.35,0.88,sin(drift*2.7+side*4.+s.phase.w))*s.shape.w;
    let pos=uv*s.dimensions.xy/s.dimensions.z;
    let tilt=dot(pos,s.direction.xy);
    let reflection=s.water.a*(0.23+0.62*(1.-s.direction.z))*pow(0.5+0.5*sin(tilt*0.78+0.45*sin(side+drift)+s.phase.y),2.);
    let spark=sin(tilt*11.+drift*6.+1.3*sin(pos.x*3.7+pos.y*5.)+s.phase.z)*cos(cross_stream*13.-clock*2.6+1.1*sin(drift*2.3+side*3.9)+s.phase.w);
    let glitter=s.sun.a*smoothstep(0.80,0.98,spark)*(0.4+0.6*s.direction.z)*(0.4+0.6*smoothstep(-1.,1.,sin(tilt+drift*0.21)));
    let body=0.5*s.channel.w;let crest=clamp(ripple*0.73+streak*0.86,0.,1.);let sunlight=clamp(reflection+glitter,0.,1.);
    let alpha=body+(1.-body)*crest;let combined=alpha+(1.-alpha)*sunlight;
    let rgb=(s.water.rgb*body*(1.-crest)+s.colour.rgb*crest)*(1.-sunlight)+s.sun.rgb*sunlight;
    return vec4<f32>(rgb/max(combined,0.0001),mask.r*s.colour.a*combined);
}
fn waves(uv:vec2<f32>) -> vec4<f32> {
    var mask=textureSample(water_mask,linear_filter,uv);
    mask.r=smoothstep(0.,max(1./255.,s.outlet.y),mask.r);
    if s.channel.x>0.5 {return river(uv,mask);}
    let dist=dot(mask.gb, vec2<f32>(65280.,255.))/65535.*length(s.dimensions.xy);
    let pos=uv*s.dimensions.xy/s.dimensions.z;
    let along=dot(pos,s.direction.xy);
    let lateral=dot(pos,vec2<f32>(-s.direction.y,s.direction.x));
    let time=s.dimensions.w;
    let base=mix(along,-dist/s.dimensions.z,s.direction.z);
    let bend=s.shape.y*(0.34*sin(lateral*1.7+time*0.29+s.phase.x)+0.17*sin(pos.x*2.3+pos.y*1.5+s.phase.y));
    let chop=s.shape.z*sin(pos.y*4.1+pos.x*3.8-time*1.8+s.phase.z);
    let p=base+bend+0.11*chop-time;
    let aa=clamp(fwidth(p),0.006,0.45);
    let crest=1.-smoothstep(s.shape.x*0.5,s.shape.x*0.5+aa,abs(fract(p+0.5)-0.5));
    let broken=mix(1.,smoothstep(-0.7,0.6,sin(lateral*3.3+base*2.2+s.phase.w)+0.55*chop),s.shape.z);
    let shore=(1.-smoothstep(0.,1.3,dist/s.dimensions.z))*s.direction.w;
    let foam=s.shape.w*shore*(0.38+0.62*crest)*(0.72+0.28*sin(pos.y*18.+pos.x*12.+time*3.+s.phase.y));
    let a=mask.r*s.colour.a*clamp(crest*broken+foam,0.,1.);
    return vec4<f32>(mix(s.colour.rgb,vec3<f32>(1.),foam*0.85),a);
}
@fragment fn fs_gamma(v:Vertex)->@location(0) vec4<f32>{let c=waves(v.uv);return vec4<f32>(c.rgb*c.a,c.a);}
@fragment fn fs_linear(v:Vertex)->@location(0) vec4<f32>{let c=waves(v.uv);let lin=select(c.rgb/12.92,pow((c.rgb+0.055)/1.055,vec3<f32>(2.4)),c.rgb>vec3<f32>(0.04045));return vec4<f32>(lin*c.a,c.a);}
