// How light a scene is, whether anything is there and how far off it is: the sun's own picture of it, what still water shows of it upside down, and it as the eye has it.

struct Scene {
    // each a matrix whose columns are the rows a place goes through: to the eye's picture, and to the sun's
    eye: mat4x4<f32>,
    sun: mat4x4<f32>,
    // where the eye is, and the time
    stands: vec4<f32>,
    // where the sun is, and how much light there is without it
    ray: vec4<f32>,
    edge: f32,
    lifted: f32,
    thick: f32,
    swim: u32,
    swimmers: array<vec4<f32>, 8>,
}

@group(0) @binding(0) var<uniform> scene: Scene;
@group(0) @binding(1) var shadow: texture_depth_2d;
@group(0) @binding(2) var nearer: sampler_comparison;
@group(0) @binding(3) var woven: texture_2d<f32>;
@group(0) @binding(4) var evenly: sampler;
@group(0) @binding(5) var mirror: texture_2d<f32>;

const SHADOWS: f32 = 1024.0;

struct Corner {
    @location(0) at: vec3<f32>,
    @location(1) way: vec3<f32>,
    // its tone and its gloss
    @location(2) coat: vec2<f32>,
    // where on the tape's cloth it lies, along and across, and whether it does
    @location(3) cloth: vec3<f32>,
    // where its part stands, a row for each of across, up and near
    @location(4) x: vec4<f32>,
    @location(5) y: vec4<f32>,
    @location(6) z: vec4<f32>,
}

struct Seen {
    @builtin(position) on: vec4<f32>,
    @location(0) at: vec3<f32>,
    @location(1) way: vec3<f32>,
    @location(2) coat: vec2<f32>,
    @location(3) cloth: vec3<f32>,
}

fn stood(corner: Corner, by: vec4<f32>) -> vec3<f32> {
    return vec3(dot(corner.x, by), dot(corner.y, by), dot(corner.z, by));
}

fn seen(corner: Corner, at: vec3<f32>) -> Seen {
    let way = stood(corner, vec4(corner.way, 0.0));
    return Seen(vec4(at, 1.0) * scene.eye, at, way, corner.coat, corner.cloth);
}

@vertex
fn over(corner: Corner) -> @builtin(position) vec4<f32> {
    return vec4(stood(corner, vec4(corner.at, 1.0)), 1.0) * scene.sun;
}

@vertex
fn upright(corner: Corner) -> Seen {
    return seen(corner, stood(corner, vec4(corner.at, 1.0)));
}

@vertex
fn upside_down(corner: Corner) -> Seen {
    var at = stood(corner, vec4(corner.at, 1.0));
    at.y = -at.y;
    at.x += sin(at.y * 23.0 + scene.stands.w * 5.0) * 0.035;
    return seen(corner, at);
}

fn unshadowed(at: vec3<f32>) -> f32 {
    let on = vec4(at, 1.0) * scene.sun;
    let uv = vec2(on.x * 0.5 + 0.5, 0.5 - on.y * 0.5);
    let aside = 0.82 / SHADOWS;
    var lit = 0.0;
    lit += textureSampleCompareLevel(shadow, nearer, uv + vec2(-aside, -aside), on.z);
    lit += textureSampleCompareLevel(shadow, nearer, uv + vec2(aside, -aside), on.z);
    lit += textureSampleCompareLevel(shadow, nearer, uv + vec2(-aside, aside), on.z);
    lit += textureSampleCompareLevel(shadow, nearer, uv + vec2(aside, aside), on.z);
    return lit / 4.0;
}

@fragment
fn lit(seen: Seen) -> @location(0) vec4<f32> {
    let own = normalize(seen.way);
    let to_eye = scene.stands.xyz - seen.at;
    let far = length(to_eye);
    let eye = to_eye / far;
    let way = select(own, -own, dot(own, eye) < 0.0);
    let sun = unshadowed(seen.at + own * scene.lifted);
    let cloth = min(textureSampleLevel(woven, evenly, seen.cloth.xy, 0.0).r * 2.6, 1.6);
    let tone = seen.coat.x * (1.0 + (cloth - 1.0) * 0.4 * seen.cloth.z);
    let ray = scene.ray.xyz;
    let toward = max(dot(way, ray), 0.0) * sun;
    let shine = pow(max(dot(way, normalize(ray + eye)), 0.0), 26.0) * sun;
    let whole = tone * (scene.ray.w * (0.72 + 0.28 * way.y) + 0.92 * toward) + seen.coat.y * shine;
    let turned = 1.0 - smoothstep(0.10, 0.52, dot(way, eye));
    let set_off = select(whole * (1.0 + scene.edge * turned), whole + scene.edge * turned * sun * tone, scene.edge > 0.0);
    return vec4(clamp(set_off, 0.0, 1.0), 1.0, far, 1.0);
}

fn wake(beside: f32, behind: f32, spread: f32, off: f32, wide: f32, lasts: f32) -> f32 {
    let aside = (beside - behind * spread - off) / wide;
    return exp(-aside * aside) * exp(-behind * lasts);
}

// Long low swells, rings round whoever sits on the water, and the two lines each of them draws behind.
@fragment
fn water(seen: Seen) -> @location(0) vec4<f32> {
    let x = seen.at.x;
    let z = seen.at.z;
    let time = scene.stands.w;
    let long = sin(z * 8.0 + sin(x * 1.1 + time * 0.6) * 1.6 + time * 1.5) * 0.5;
    let short = sin(z * 15.0 - x * 1.7 + time * 2.1) * 0.32;
    let slant = sin(x * 4.3 + z * 5.0 + time * 1.2) * 0.18;
    var light = seen.coat.x + seen.coat.y * (long + short + slant);
    for (var i = 0u; i < scene.swim; i++) {
        let away = vec2(x, z) - scene.swimmers[i].xy;
        let way = scene.swimmers[i].zw;
        let r = length(away);
        light += 0.14 * sin(r * 20.0 - time * 6.5) * exp(-r * 2.4);
        let behind = -dot(away, way);
        if behind > 0.0 {
            let beside = abs(away.x * way.y - away.y * way.x);
            light += 0.42 * wake(beside, behind, 0.30, 0.14, 0.045, 0.62);
            light += 0.20 * wake(beside, behind, 0.17, 0.06, 0.04, 0.9);
        }
    }
    let below = textureLoad(mirror, vec2<i32>(seen.on.xy), 0).r;
    let sea = clamp(light, 0.0, 1.0) * scene.thick + below * (1.0 - scene.thick);
    return vec4(sea, 1.0, distance(scene.stands.xyz, seen.at), 1.0);
}
