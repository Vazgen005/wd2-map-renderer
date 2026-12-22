"""Vulkan interpolation worker embedded in wd2-map. Input: SVG layers only."""

import json
import sys
import xml.etree.ElementTree as ET

import numpy as np
import wgpu as g


def triangle(path, ramps):
    p = np.fromstring(path.attrib["d"][1:-1].replace("L", " "), sep=" ").reshape(3, 2)
    ramp = ramps[path.attrib["fill"]]
    a, b = np.array([float(ramp.attrib[k]) for k in ("x1", "y1", "x2", "y2")]).reshape(
        2, 2
    )
    return p, (p - a) @ (b - a) / ((b - a) @ (b - a)), ramp


def fields(layers):
    root = ET.fromstring(
        '<svg xmlns:inkscape="http://www.inkscape.org/namespaces/inkscape">'
        + "".join(layers)
        + "</svg>"
    )
    ramps = {f"url(#{r.get('id')})": r for r in root.iter("linearGradient")}
    channels = []
    points = None
    gain = []
    for channel in ("red", "green", "blue"):
        group = root.find(f'.//g[@id="water-{channel}"]')
        gain.append(float(group.attrib["data-gain"]))
        tris = [
            triangle(p, ramps) for p in group.iter("path") if p.get("fill") != "none"
        ]
        coords = np.vstack([p for p, _, _ in tris])
        if channels and not np.array_equal(points, coords):
            raise ValueError("water channel triangles differ")
        points = coords
        channels.append(np.concatenate([t for _, t, _ in tris]))
    values = np.column_stack(channels) * 255 / np.array(gain, "f")
    if not np.allclose(values, np.rint(values), atol=1e-5) or not np.all(
        (values >= -1e-5) & (values <= 255.00001)
    ):
        raise ValueError("water gradients no longer encode UNORM8 vertices")
    clouds = []
    alpha = None
    for path in root.findall('.//mask[@id="cloud-opacity"]//path'):
        if path.get("fill") == "none":
            continue
        p, t, ramp = triangle(path, ramps)
        stops = [
            int(s.attrib["stop-color"][1:3], 16)
            for s in ramp
            if "data-step" not in s.attrib
        ]
        if len(stops) != 64:
            raise ValueError("expected 64 cloud stops")
        if len(set(stops)) == 1:
            # Constant faces have no gradient axis.
            clouds.append((p, None, stops[0]))
        else:
            if alpha is not None and alpha != stops:
                raise ValueError("inconsistent cloud ramps")
            alpha = stops
            clouds.append((p, t, None))
    if alpha is None:
        alpha = [clouds[0][2] if clouds else 0] * 64
    cloud = [
        np.column_stack(
            [p, t if t is not None else np.full(3, (alpha.index(c) + 0.5) / 64)]
        )
        for p, t, c in clouds
    ]
    return gain, alpha, points, np.rint(values).astype("u1"), cloud


SHADER = """
struct V { @builtin(position) pos: vec4f, @location(0) @interpolate(perspective, centroid) color:vec3f };
@vertex fn vs(@location(0) xy:vec2f, @location(1) attr:TYPE)->V {
    return V(vec4f(xy,0.,1.),VALUE);
}
const ramp = array<u32,64>(ALPHA);
@fragment fn fs(v:V)->@location(0) vec4f {
    let z=u32(clamp((v.color.x*64.-0.5)*256.+0.5,0.,16128.));
    let i=z>>8u;
    let t=z&255u;
    let a=((ramp[i]*(256u-t)+ramp[min(i+1u,63u)]*t)*257u+128u)>>8u;
    return vec4f(v.color*vec3f(GAIN),f32(a)/65535.);
}
"""

READ = """
@group(0) @binding(0) var tex:texture_multisampled_2d<f32>;
@group(0) @binding(1) var<storage,read_write> dst:array<vec4u>;
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id:vec3u) {
    let size=textureDimensions(tex);
    if (any(id.xy>=size)) {return;}
    let n=id.y*size.x+id.x;
    for(var k=0;k<4;k++){dst[n][k]=pack4x8unorm(textureLoad(tex,vec2i(id.xy),k));}
}
"""


def draw(layers, origin, scale, size, viewport):
    gain, alpha, points, colors, cloud = fields(layers)
    w, h = viewport
    center = (origin + np.array(size) / (2 * scale)).astype("f")
    adapter = g.gpu.request_adapter_sync(power_preference="high-performance")
    if adapter.info["backend_type"] != "Vulkan":
        raise RuntimeError("expected Vulkan")
    device = adapter.request_device_sync()
    fmt = "rgba8unorm"
    tex = device.create_texture(
        size=(w, h, 1),
        format=fmt,
        sample_count=4,
        usage=g.TextureUsage.RENDER_ATTACHMENT | g.TextureUsage.TEXTURE_BINDING,
    )
    enc = device.create_command_encoder()
    render = enc.begin_render_pass(
        color_attachments=[
            {
                "view": tex.create_view(),
                "load_op": "clear",
                "clear_value": (0, 0, 0, 0),
                "store_op": "store",
            }
        ]
    )
    for mask in (False, True):
        if mask and not cloud:
            break
        vertices = np.vstack(cloud) if mask else points
        packed = np.zeros((len(vertices), 3), "f")
        packed[:, :2] = (vertices[:, :2].astype("f") - center) * np.array(
            [2 * scale / w, -2 * scale / h], "f"
        )
        if mask:
            packed[:, 2] = vertices[:, 2]
        else:
            packed.view("u1")[:, 8:11] = colors
        buf = device.create_buffer_with_data(data=packed, usage=g.BufferUsage.VERTEX)
        code = SHADER.replace("TYPE", "f32" if mask else "vec4f").replace(
            "VALUE", "vec3f(attr)" if mask else "attr.xyz"
        )
        code = code.replace("GAIN", ",".join(map(str, gain))).replace(
            "ALPHA", ",".join(f"{a}u" for a in alpha)
        )
        shader = device.create_shader_module(code=code)
        attrs = [
            {"shader_location": 0, "offset": 0, "format": "float32x2"},
            {
                "shader_location": 1,
                "offset": 8,
                "format": "float32" if mask else "unorm8x4",
            },
        ]
        pipeline = device.create_render_pipeline(
            layout="auto",
            vertex={
                "module": shader,
                "entry_point": "vs",
                "buffers": [{"array_stride": 12, "attributes": attrs}],
            },
            fragment={
                "module": shader,
                "entry_point": "fs",
                "targets": [{"format": fmt, "write_mask": 8 if mask else 7}],
            },
            multisample={"count": 4},
        )
        render.set_pipeline(pipeline)
        render.set_vertex_buffer(0, buf)
        render.draw(len(vertices))
    render.end()
    dst = device.create_buffer(
        size=16 * w * h, usage=g.BufferUsage.STORAGE | g.BufferUsage.COPY_SRC
    )
    pipe = device.create_compute_pipeline(
        layout="auto",
        compute={
            "module": device.create_shader_module(code=READ),
            "entry_point": "main",
        },
    )
    group = device.create_bind_group(
        layout=pipe.get_bind_group_layout(0),
        entries=[
            {"binding": 0, "resource": tex.create_view()},
            {"binding": 1, "resource": {"buffer": dst}},
        ],
    )
    compute = enc.begin_compute_pass()
    compute.set_pipeline(pipe)
    compute.set_bind_group(0, group)
    compute.dispatch_workgroups((w + 7) // 8, (h + 7) // 8)
    compute.end()
    device.queue.submit([enc.finish()])
    dx, dy = (np.array(viewport) - size) // 2
    return np.frombuffer(device.queue.read_buffer(dst), "u1").reshape(h, w, 16)[
        dy : dy + size[1], dx : dx + size[0]
    ]


if __name__ == "__main__":
    sys.stdout.buffer.write(draw(*json.load(sys.stdin)).tobytes())
