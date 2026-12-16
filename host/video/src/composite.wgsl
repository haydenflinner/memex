// r[impl video.graph]
// Each node consumes the previous composite. Coordinates, scale and
// opacity have already been sampled at the requested frame in Lina.
struct Node {
    rect: vec4f,
    rgba: vec4f,
    // operation: 0 = card, 1 = disc, 2 = grade, 3 = glyph coverage
    mode: vec4f,
}
@group(0) @binding(0) var<storage, read> nodes: array<Node>;
@group(0) @binding(1) var<storage, read> coverage: array<f32>;
@group(0) @binding(2) var<storage, read_write> pixels: array<u32>;

@compute @workgroup_size(8, 8)
fn compose(@builtin(global_invocation_id) gid: vec3u) {
    let i = gid.y * 640u + gid.x;
    var rgb = vec3f(0);
    for (var n = 0u; n < arrayLength(&nodes); n++) {
        let node = nodes[n];
        let uv = (vec2f(gid.xy) + 0.5 - node.rect.xy) / node.rect.zw;
        if (any(uv < vec2f(0)) || any(uv >= vec2f(1))) { continue; }
        var a = node.rgba.a;
        var src = node.rgba.rgb;
        switch u32(node.mode.x) {
            case 1u: { a *= clamp((0.5 - distance(uv, vec2f(0.5))) * node.rect.z, 0., 1.); }
            case 2u: { src *= rgb; }
            case 3u: { a *= coverage[u32(node.mode.z) + u32(uv.y * node.rect.w) * u32(node.rect.z) + u32(uv.x * node.rect.z)]; }
            default: {}
        }
        if (node.mode.y > 0.) { src = 1. - (1. - src) * (1. - rgb); }
        rgb = mix(rgb, src, a);
    }
    pixels[i] = pack4x8unorm(vec4f(rgb, 1));
}
