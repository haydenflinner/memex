//! Native device for the Lina movie sampler. One compute dispatch per
//! requested point. A mapped buffer feeds either a tile or the muxer.
use ab_glyph::{point, Font, FontRef, ScaleFont};
use serde_json::Value;
use std::{
    env, fs,
    io::Write,
    process::{Command, Stdio},
};
use wgpu::{util::DeviceExt, *};

const W: usize = 640;
const H: usize = 360;
const SIZE: u64 = (W * H * 4) as u64;

fn mask(font: &FontRef, dst: &mut [f32], width: usize, height: usize, text: &str) {
    let font = font.as_scaled(height as f32);
    let mut cursor = point(0., font.ascent());
    for ch in text.chars() {
        let mut glyph = font.scaled_glyph(ch);
        glyph.position = cursor;
        cursor.x += font.h_advance(glyph.id);
        if let Some(outline) = font.outline_glyph(glyph) {
            let min = outline.px_bounds().min;
            outline.draw(|x, y, c| {
                let x = (x as i32 + min.x as i32) as usize;
                let y = (y as i32 + min.y as i32) as usize;
                if x < width && y < height {
                    dst[y * width + x] = c;
                }
            });
        }
    }
}

struct Gpu {
    device: Device,
    queue: Queue,
    pipeline: ComputePipeline,
    output: Buffer,
    staging: Buffer,
    font: FontRef<'static>,
}
impl Gpu {
    async fn new() -> Self {
        let adapter = Instance::default()
            .request_adapter(&RequestAdapterOptions::default())
            .await
            .unwrap();
        eprintln!("{:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&DeviceDescriptor::default())
            .await
            .unwrap();
        let module = device.create_shader_module(include_wgsl!("composite.wgsl"));
        let pipeline = device.create_compute_pipeline(&ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &module,
            entry_point: Some("compose"),
            compilation_options: Default::default(),
            cache: None,
        });
        let buffer = |usage| {
            device.create_buffer(&BufferDescriptor {
                label: None,
                size: SIZE,
                usage,
                mapped_at_creation: false,
            })
        };
        let output = buffer(BufferUsages::STORAGE | BufferUsages::COPY_SRC);
        let staging = buffer(BufferUsages::MAP_READ | BufferUsages::COPY_DST);
        let font = FontRef::try_from_slice(include_bytes!(
            "../../typeset/fonts/DejaVuSansMono-Bold.ttf"
        ))
        .unwrap();
        Self {
            device,
            queue,
            pipeline,
            output,
            staging,
            font,
        }
    }

    fn render(&self, frame: &Value) -> Vec<u8> {
        let mut nodes = Vec::<f32>::new();
        let mut coverage = vec![0f32];
        for op in frame["nodes"].as_array().unwrap() {
            let number = |k: &str| op[k].as_f64().unwrap() as f32;
            let (w, h) = (number("w"), number("h"));
            let color = op["color"].as_u64().unwrap();
            let offset = coverage.len();
            if number("kind") == 3. {
                assert!(w <= W as f32 && h <= H as f32);
                coverage.resize(offset + w as usize * h as usize, 0.);
                mask(
                    &self.font,
                    &mut coverage[offset..],
                    w as usize,
                    h as usize,
                    op["text"].as_str().unwrap(),
                );
            }
            let channel = |shift: u32| ((color >> shift) & 255) as f32 / 255.;
            nodes.extend([
                number("x"),
                number("y"),
                w,
                h,
                channel(16),
                channel(8),
                channel(0),
                number("alpha"),
                number("kind"),
                number("screen"),
                offset as f32,
                0.,
            ]);
        }
        let upload = |data: &[f32]| {
            self.device.create_buffer_init(&util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(data),
                usage: BufferUsages::STORAGE,
            })
        };
        let a = upload(&nodes);
        let b = upload(&coverage);
        let group = self.device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: a.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: b.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: self.output.as_entire_binding(),
                },
            ],
        });
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(W as u32 / 8, H as u32 / 8, 1);
        }
        enc.copy_buffer_to_buffer(&self.output, 0, &self.staging, 0, SIZE);
        self.queue.submit([enc.finish()]);
        let slice = self.staging.slice(..);
        slice.map_async(MapMode::Read, |v| v.unwrap());
        self.device.poll(PollType::wait_indefinitely()).unwrap();
        let data = slice.get_mapped_range().unwrap().to_vec();
        self.staging.unmap();
        data
    }
}

// r[impl video.sheet]
fn main() {
    let args: Vec<_> = env::args().collect();
    let job: Value = serde_json::from_slice(&fs::read(&args[1]).unwrap()).unwrap();
    let frames = job["frames"].as_array().unwrap();
    let cols = job["cols"].as_u64().unwrap() as usize;
    let gpu = pollster::block_on(Gpu::new());
    if cols == 0 {
        let (num, den) = job["rate"].as_str().unwrap().split_once('/').unwrap();
        for (i, f) in frames.iter().enumerate() {
            assert_eq!(f["frame_index"], i);
            let (sample, _) =
                sample_position(i as u64, num.parse().unwrap(), den.parse().unwrap(), 48000);
            assert_eq!(f["sample"]["index"], sample);
        }
        let mut mux = Command::new("ffmpeg")
            .args([
                "-loglevel",
                "error",
                "-y",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-s",
                "640x360",
                "-framerate",
                job["rate"].as_str().unwrap(),
                "-i",
                "pipe:0",
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                "mpeg4",
                "-q:v",
                "3",
                "-f",
                "mp4",
                &args[2],
            ])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        for f in frames {
            mux.stdin
                .as_mut()
                .unwrap()
                .write_all(&gpu.render(f))
                .unwrap();
        }
        assert!(mux.wait().unwrap().success());
    } else {
        assert!(frames.len() <= 100 && frames.len() % cols == 0);
        let mut sheet = vec![0; frames.len() * SIZE as usize];
        for (i, f) in frames.iter().enumerate() {
            for (y, row) in gpu.render(f).chunks_exact(W * 4).enumerate() {
                let start = ((i / cols * H + y) * cols + i % cols) * W * 4;
                sheet[start..start + row.len()].copy_from_slice(row);
            }
        }
        let mut enc = png::Encoder::new(
            fs::File::create(&args[2]).unwrap(),
            (W * cols) as u32,
            (H * frames.len() / cols) as u32,
        );
        enc.set_color(png::ColorType::Rgba);
        enc.write_header()
            .unwrap()
            .write_image_data(&sheet)
            .unwrap();
    }
}

// r[impl video.clock]
// Reject a discontinuity before feeding frames to the constant-rate muxer.
fn sample_position(frame: u64, num: u64, den: u64, hz: u64) -> (u64, u64) {
    let scaled = frame as u128 * den as u128 * hz as u128;
    ((scaled / num as u128) as u64, (scaled % num as u128) as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    // r[verify video.clock]
    #[test]
    fn absolute_positions_across_tempo_boundaries() {
        for (num, den) in [(24000, 1001), (24, 1), (30, 1), (60, 1)] {
            let mut tick = 0u64;
            let mut edge = 0;
            for i in 0..=100_000 {
                let (sample, fraction) = sample_position(i, num, den, 48000);
                let time = i * den * 960_000_000 / num;
                assert_eq!(time * num, (sample * num + fraction) * 20000);
                loop {
                    let width = match tick {
                        0..3840 => 500000,
                        3840..11520 => 625000,
                        _ => 400000,
                    };
                    if edge + width > time {
                        break;
                    }
                    tick += 1;
                    edge += width;
                }
                let (bar, beat, sub) = (tick / 3840, tick / 960 % 4, tick % 960);
                let k = (4 * bar + beat) * 960 + sub;
                let rebuilt = k.min(3840) * 500000
                    + k.saturating_sub(3840).min(7680) * 625000
                    + k.saturating_sub(11520) * 400000
                    + (time - edge);
                assert_eq!(rebuilt * num, i * den * 960_000_000);
            }
        }
    }
}
