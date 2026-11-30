//! Hardware check of the production text shader, texture layout and uploads. Run with
//! `cargo test --locked --features gpu-tests font_gpu` on a machine with a GPU.
//! The regular headless regression suite also checks that canvas transforms preserve UV sizes.
use super::*;
use wgpu::util::DeviceExt;

struct ResetFont;
impl Drop for ResetFont {
    fn drop(&mut self) {
        crate::system_font::select("");
        crate::system_font::set_pixel_scale(1.0);
    }
}

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
    globals: wgpu::Buffer,
    group: wgpu::BindGroup,
    font: wgpu::Texture,
    font_custom_height: u32,
    cards: wgpu::Texture,
    revision: u64,
}

impl Gpu {
    fn new() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter =
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
                .expect("gpu-tests requires a GPU or software graphics adapter");
        eprintln!("font GPU regression: {:?}", adapter.get_info());
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        let (view, font, font_custom_height) = make_font_texture(&device, &queue);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("production shapes"),
            source: wgpu::ShaderSource::Wgsl(shape_shader(font_custom_height).into()),
        });
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("font regression"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Shape>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attrs,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let globals = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: std::mem::size_of::<Globals>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let rects = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (SPRITES * 16) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let cards = card_texture(&device, CARD_SIDE[1]);
        let skin = Renderer::skin_view(&device, &queue, &rects, &Atlas::default());
        let group = Renderer::shape_group(
            &device,
            &pipeline.get_bind_group_layout(0),
            &globals,
            &rects,
            &sampler,
            &skin,
            &view,
            &view,
            &cards.create_view(&Default::default()),
        );
        Self {
            device,
            queue,
            pipeline,
            globals,
            group,
            font,
            font_custom_height,
            cards,
            revision: 0,
        }
    }

    fn draw(&mut self, shapes: &[Shape], scale: f32) -> (u32, u32, Vec<u8>) {
        upload_font_glyphs(
            &self.queue,
            &self.font,
            self.font_custom_height,
            &mut self.revision,
        );
        let (w, h) = ((256.0 * scale) as u32, (128.0 * scale) as u32);
        let size = wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        };
        let target = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        self.queue.write_buffer(
            &self.globals,
            0,
            bytemuck::bytes_of(&Globals::new([w as f32, h as f32], scale, [0.0; 2])),
        );
        let instances = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(shapes),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let bpr = (w * 4).div_ceil(256) * 256;
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(bpr * h),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let view = target.create_view(&Default::default());
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.set_vertex_buffer(0, instances.slice(..));
            pass.draw(0..SHAPE_VERTICES, 0..shapes.len() as u32);
        }
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(bpr),
                    rows_per_image: None,
                },
            },
            size,
        );
        self.queue.submit([encoder.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |result| result.unwrap());
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .unwrap();
        let data = buffer.slice(..).get_mapped_range().unwrap();
        let pixels = data
            .chunks_exact(bpr as usize)
            .flat_map(|row| row[..w as usize * 4].iter().copied())
            .collect();
        (w, h, pixels)
    }
}

/// Linear filtering of the independent CPU raster, with transparent padding around the glyph.
fn sample(glyph: &crate::system_font::Glyph, x: f32, y: f32) -> f32 {
    let (x, y) = (x - 0.5, y - 0.5);
    let (left, top) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let mut alpha = 0.0;
    for (dy, wy) in [(0, 1.0 - fy), (1, fy)] {
        for (dx, wx) in [(0, 1.0 - fx), (1, fx)] {
            let (cx, cy) = (left + dx, top + dy);
            if cx >= 0
                && cy >= 0
                && cx < glyph.metrics.width as i32
                && cy < glyph.metrics.height as i32
            {
                alpha +=
                    glyph.pixels[cy as usize * glyph.metrics.width + cx as usize] as f32 * wx * wy;
            }
        }
    }
    alpha
}

fn opaque_art_pixels(shapes: &[Shape], scale: f32, width: u32, height: u32) -> Vec<[f32; 4]> {
    let mut expected = vec![[0.0; 4]; (width * height) as usize];
    for shape in shapes.iter().filter(|shape| shape.fill[3] == 1.0) {
        let left = (shape.center[0] - shape.half[0]) * scale;
        let right = (shape.center[0] + shape.half[0]) * scale;
        let top = (shape.center[1] - shape.half[1]) * scale;
        let bottom = (shape.center[1] + shape.half[1]) * scale;
        for y in (top.floor().max(0.0) as u32)..(bottom.ceil().min(height as f32) as u32) {
            let overlap_y = (bottom.min(y as f32 + 1.0) - top.max(y as f32)).max(0.0);
            for x in (left.floor().max(0.0) as u32)..(right.ceil().min(width as f32) as u32) {
                let overlap_x = (right.min(x as f32 + 1.0) - left.max(x as f32)).max(0.0);
                let pixel = &mut expected[(y * width + x) as usize];
                for (channel, value) in pixel.iter_mut().enumerate() {
                    *value += shape.fill[channel] * overlap_x * overlap_y;
                }
            }
        }
    }
    expected
}

#[test]
fn font_gpu_menu_icons_have_no_translucent_seams_at_native_resolution() {
    struct ResetGrid;
    impl Drop for ResetGrid {
        fn drop(&mut self) {
            set_art_grid(None);
            set_text_grid(None);
        }
    }
    let _reset = ResetGrid;
    set_text_grid(None);
    let mut gpu = Gpu::new();
    let check = |shapes: &[Shape], scale: f32, width, height, pixels: &[u8]| {
        let expected = opaque_art_pixels(shapes, scale, width, height);
        let mut checked = 0;
        let mut wrong = 0;
        for (index, expected) in expected
            .iter()
            .enumerate()
            .filter(|(_, pixel)| pixel[3] > 0.999)
        {
            checked += 1;
            if (0..4).any(|channel| {
                (pixels[index * 4 + channel] as f32 - expected[channel] * 255.0).abs() > 2.0
            }) {
                wrong += 1;
            }
        }
        assert!(checked > 100);
        (checked, wrong)
    };
    let mut before = crate::hit::Canvas::default();
    crate::menu::note(&mut before, crate::menu::Item::Play, 90.3, 61.7, 31.25);
    let (width, height, pixels) = gpu.draw(&before.shapes, 2.25);
    let (_, old_seams) = check(&before.shapes, 2.25, width, height, &pixels);
    assert!(
        old_seams > 0,
        "the fixture must reproduce the reported seams"
    );
    eprintln!("before pixel alignment: {old_seams} interior pixels differ");
    if let Some(dir) = std::env::var_os("TAIKO_GPU_SHOTS") {
        image::save_buffer(
            std::path::Path::new(&dir).join("menu-before.png"),
            &pixels,
            width,
            height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
    for scale in [1.0, 1.5, 2.25, 3.0, 4.5] {
        set_art_grid(Some(scale));
        for item in crate::menu::ITEMS {
            for radius in [17.3, 31.25] {
                let mut c = crate::hit::Canvas::default();
                crate::menu::note(&mut c, item, 90.3, 61.7, radius);
                let (width, height, pixels) = gpu.draw(&c.shapes, scale);
                let (checked, wrong) = check(&c.shapes, scale, width, height, &pixels);
                assert_eq!(
                    wrong, 0,
                    "{item:?}, radius {radius}, scale {scale}: {wrong}/{checked} interior pixels differ"
                );
                if scale == 2.25
                    && item == crate::menu::Item::Play
                    && radius == 31.25
                    && let Some(dir) = std::env::var_os("TAIKO_GPU_SHOTS")
                {
                    image::save_buffer(
                        std::path::Path::new(&dir).join("menu-after.png"),
                        &pixels,
                        width,
                        height,
                        image::ColorType::Rgba8,
                    )
                    .unwrap();
                }
            }
        }
    }
}

#[test]
fn font_gpu_samples_the_same_glyph_at_every_screen_and_canvas_scale() {
    use crate::system_font;
    let _reset = ResetFont;
    assert!(system_font::select("Abel"));
    let mut gpu = Gpu::new();
    // Switch away and back to exercise reusing GPU atlas slots with fresh uploads too.
    for _ in 0..2 {
        system_font::select("");
        system_font::select("Abel");
        let mut canvas = Canvas::<()>::default();
        canvas.text(20.0, 20.0, system_font::cap(), rgba(0xffffff, 1.0), "Wi12");
        let original = canvas.shapes.clone();
        for canvas_scale in [0.5, 1.0, 1.5] {
            canvas.shapes = original.clone();
            canvas.transform_since(0, [0.0; 2], canvas_scale, 0.0, 0.0);
            for screen_scale in [0.5, 1.0, 1.5, 2.0, 3.0] {
                let (w, h, pixels) = gpu.draw(&canvas.shapes, screen_scale);
                let mut checked = 0;
                let mut wrong = 0;
                for shape in &canvas.shapes {
                    let glyph =
                        system_font::glyph_in_slot((shape.params[3] - system_font::BASE) as usize);
                    let origin = [
                        shape.center[0] - shape.half[0],
                        shape.center[1] - shape.half[1],
                    ];
                    for y in 0..h {
                        for x in 0..w {
                            let gx = ((x as f32 + 0.5) / screen_scale - origin[0]) / canvas_scale;
                            let gy = ((y as f32 + 0.5) / screen_scale - origin[1]) / canvas_scale;
                            if gx < 0.0
                                || gy < 0.0
                                || gx >= glyph.metrics.width as f32
                                || gy >= glyph.metrics.height as f32
                            {
                                continue;
                            }
                            let actual = pixels[((y * w + x) * 4 + 3) as usize] as f32;
                            let expected = sample(&glyph, gx, gy);
                            checked += 1;
                            if (actual - expected).abs() > 3.0 {
                                wrong += 1;
                            }
                        }
                    }
                }
                assert!(checked > 20);
                assert!(
                    wrong * 100 < checked,
                    "canvas scale {canvas_scale}, screen scale {screen_scale}: {wrong}/{checked} pixels differ from the CPU glyph"
                );
                if let Some(dir) = std::env::var_os("TAIKO_GPU_SHOTS") {
                    let path = std::path::Path::new(&dir)
                        .join(format!("font-gpu-{canvas_scale}-{screen_scale}.png"));
                    image::save_buffer(path, &pixels, w, h, image::ColorType::Rgba8).unwrap();
                }
            }
        }
    }
}

#[test]
fn font_gpu_large_titles_use_native_density_rasters() {
    use crate::system_font;
    let _reset = ResetFont;
    assert!(system_font::select("Abel"));
    let mut gpu = Gpu::new();
    for density in [1.0, 2.0, 3.0, 4.0] {
        system_font::set_pixel_scale(density);
        let mut canvas = Canvas::<()>::default();
        canvas.text(10.25, 20.25, 48.0, rgba(0xffffff, 1.0), "SETTINGS");
        let (w, h, pixels) = gpu.draw(&canvas.shapes, density);
        let mut checked = 0;
        let mut wrong = 0;
        for shape in &canvas.shapes {
            let glyph = system_font::glyph_in_slot((shape.params[3] - system_font::BASE) as usize);
            let unit = shape.half[1] * 2.0 / glyph.metrics.height as f32;
            assert!((unit * density - 1.0).abs() < 0.025);
            let origin = [
                shape.center[0] - shape.half[0],
                shape.center[1] - shape.half[1],
            ];
            for y in 0..h {
                for x in 0..w {
                    let gx = ((x as f32 + 0.5) / density - origin[0]) / unit;
                    let gy = ((y as f32 + 0.5) / density - origin[1]) / unit;
                    if gx < 0.0
                        || gy < 0.0
                        || gx >= glyph.metrics.width as f32
                        || gy >= glyph.metrics.height as f32
                    {
                        continue;
                    }
                    let actual = pixels[((y * w + x) * 4 + 3) as usize] as f32;
                    let expected = sample(&glyph, gx, gy);
                    checked += 1;
                    if (actual - expected).abs() > 3.0 {
                        wrong += 1;
                    }
                }
            }
        }
        assert!(checked > 1000);
        assert!(
            wrong * 100 < checked,
            "density {density}: {wrong}/{checked} pixels differ from the native raster"
        );
        if let Some(dir) = std::env::var_os("TAIKO_GPU_SHOTS") {
            let path = std::path::Path::new(&dir).join(format!("font-gpu-title-{density}.png"));
            image::save_buffer(path, &pixels, w, h, image::ColorType::Rgba8).unwrap();
        }
    }
}

#[test]
fn card_pictures_gpu_draw_their_own_strip() {
    let mut gpu = Gpu::new();
    let [w, h] = CARD_CELL;
    let strip = |rgb: [u8; 3]| -> Vec<u8> {
        (0..w * h)
            .flat_map(|_| [rgb[0], rgb[1], rgb[2], 255])
            .collect()
    };
    // Its neighbours in the texture, beside and below it, in other colours.
    let per = CARD_SIDE[0] / w;
    let slot = per + 1;
    for (s, rgb) in [
        (slot - 1, [255, 0, 0]),
        (slot, [0, 255, 0]),
        (slot + 1, [0, 0, 255]),
        (slot - per, [255, 255, 0]),
        (slot + per, [255, 0, 255]),
    ] {
        write_card(&gpu.queue, &gpu.cards, s, &strip(rgb));
    }
    let path = std::path::Path::new("/songs/a/bg.png");
    let mut canvas = Canvas::<()> {
        card_slots: std::sync::Arc::new([(path_picture_key(path), slot)].into()),
        ..Default::default()
    };
    // As wide as the target and a third of it tall: its middle, cut to it.
    assert!(canvas.card_picture(
        path,
        [8.0, 40.0, 240.0, 48.0],
        [1.0; 4],
        0.0,
        [0.0; 2],
        None
    ));
    let (width, _, pixels) = gpu.draw(&canvas.shapes, 1.0);
    let at = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    for (x, y) in [(10, 42), (128, 64), (245, 85), (128, 41), (128, 86)] {
        assert_eq!(at(x, y), [0, 255, 0, 255], "its own strip at {x}, {y}");
    }
    // As tall as the rect (its width is cut by the canvas's clip, which this doesn't apply).
    assert_eq!(at(128, 36)[3], 0, "nothing above it");
    assert_eq!(at(128, 92)[3], 0, "nothing below it");

    // Rounded: its corners are cut, the rest of it is its strip as before.
    let mut canvas = Canvas::<()> {
        card_slots: std::sync::Arc::new([(path_picture_key(path), slot)].into()),
        ..Default::default()
    };
    assert!(canvas.card_picture(
        path,
        [8.0, 40.0, 240.0, 48.0],
        [1.0; 4],
        8.0,
        [0.0; 2],
        None
    ));
    let (width, _, pixels) = gpu.draw(&canvas.shapes, 1.0);
    let at = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    for (x, y) in [(8, 40), (247, 40), (8, 87), (247, 87)] {
        assert_eq!(at(x, y)[3], 0, "its corner at {x}, {y} is cut");
    }
    for (x, y) in [(20, 64), (128, 41), (240, 64)] {
        assert_eq!(at(x, y), [0, 255, 0, 255], "its own strip at {x}, {y}");
    }
}

#[test]
fn card_pictures_gpu_go_grey_towards_the_faded_side() {
    let mut gpu = Gpu::new();
    let [w, h] = CARD_CELL;
    let red: Vec<u8> = (0..w * h).flat_map(|_| [255, 0, 0, 255]).collect();
    write_card(&gpu.queue, &gpu.cards, 0, &red);
    let path = std::path::Path::new("/songs/a/bg.png");
    let mut canvas = Canvas::<()> {
        card_slots: std::sync::Arc::new([(path_picture_key(path), 0)].into()),
        ..Default::default()
    };
    // `config::CardFade::ToRight`: all its colour at the left, grey at the right.
    let greys = crate::config::CardFade::ToRight.greys();
    assert!(canvas.card_picture(path, [8.0, 40.0, 240.0, 48.0], [1.0; 4], 0.0, greys, None));
    let (width, _, pixels) = gpu.draw(&canvas.shapes, 1.0);
    let at = |x: u32, y: u32| {
        let i = ((y * width + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let spread = |[r, g, b]: [u8; 3]| r.max(g).max(b) - r.min(g).min(b);
    let (left, middle, right) = (at(9, 64), at(128, 64), at(246, 64));
    assert!(spread(left) > 240, "red at the left: {left:?}");
    assert!(
        spread(right) < spread(middle) && spread(middle) < spread(left),
        "greyer to the right: {left:?} {middle:?} {right:?}"
    );
    assert!(spread(right) < 60, "close to grey at the right: {right:?}");
}

#[test]
fn card_pictures_gpu_come_in_across_out_of_nothing_with_no_edge() {
    let mut gpu = Gpu::new();
    let [w, h] = CARD_CELL;
    let green: Vec<u8> = (0..w * h).flat_map(|_| [0, 255, 0, 255]).collect();
    write_card(&gpu.queue, &gpu.cards, 0, &green);
    let path = std::path::Path::new("/songs/a/bg.png");
    let mut canvas = Canvas::<()> {
        card_slots: std::sync::Arc::new([(path_picture_key(path), 0)].into()),
        ..Default::default()
    };
    // Song select's cards: nothing of it over the left third, all of it at the right edge.
    let come = Some([1.0 / 3.0, 1.0]);
    assert!(canvas.card_picture(
        path,
        [8.0, 40.0, 240.0, 48.0],
        [1.0; 4],
        0.0,
        [0.0; 2],
        come
    ));
    let (width, _, pixels) = gpu.draw(&canvas.shapes, 1.0);
    let alpha = |x: u32| pixels[((64 * width + x) * 4 + 3) as usize];
    for x in [10, 40, 80, 86] {
        assert_eq!(alpha(x), 0, "none of it at {x}");
    }
    assert!(alpha(246) > 245, "all of it at the right: {}", alpha(246));
    // Coming in a little at a time: no step anywhere along it.
    let along: Vec<u8> = (88..247).map(alpha).collect();
    for pair in along.windows(2) {
        assert!(pair[1] >= pair[0], "only ever more of it: {along:?}");
        assert!(pair[1] - pair[0] <= 4, "no edge: {along:?}");
    }
}

#[test]
fn song_selects_ground_in_one_shape_looks_as_the_shapes_it_replaced_did() {
    let mut gpu = Gpu::new();
    // 250 x 100 units at 1 px each: the bands are 2 px tall, the side shades 50 px wide.
    let (w, h) = (250.0, 100.0);
    let under = |c: &mut Canvas<()>| c.rect(0.0, 0.0, 256.0, 128.0, rgba(0xd0a040, 1.0));
    let (ground, dim, edge) = (0x0a0c14, 0.72, 0.6);
    // As `style::ground` drew it: a tint, a shade in from each side, eight bands top and bottom.
    let mut old = Canvas::<()>::default();
    under(&mut old);
    old.rect(0.0, 0.0, w, h, rgba(ground, dim));
    let side = w * 0.2;
    let (strong, clear) = (rgba(ground, edge), rgba(ground, 0.0));
    old.shade_eased([0.0, 0.0], [side, h], 0.0, strong, clear);
    old.shade_eased([w - side, 0.0], [side, h], 0.0, clear, strong);
    let band = h * 0.16 / 8.0;
    for k in 0..8 {
        let f = 1.0 - (k as f32 + 0.5) / 8.0;
        let col = rgba(ground, edge * f * f * (3.0 - 2.0 * f) / 2.0);
        old.rect(0.0, k as f32 * band, w, band, col);
        old.rect(0.0, h - (k + 1) as f32 * band, w, band, col);
    }
    let mut new = Canvas::<()>::default();
    under(&mut new);
    new.ground_shade([0.0, 0.0], [w, h], rgba(ground, dim), edge);
    assert_eq!(new.shapes.len(), 2, "one shape for the ground");
    let (_, _, a) = gpu.draw(&old.shapes, 1.0);
    let (_, _, b) = gpu.draw(&new.shapes, 1.0);
    // Laid over one another in 8 bits each time, the old shapes round a little differently.
    let worst = a
        .iter()
        .zip(&b)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap_or(0);
    assert!(worst <= 3, "at most rounding apart: {worst}");
    // And it is the ground: darker at the sides and the top than in the middle.
    let px = |x: usize, y: usize| b[(y * 256 + x) * 4] as i32;
    assert!(px(2, 50) < px(125, 50) && px(125, 1) < px(125, 50));
}

/// The background's shader alone over a 256 x 128 target, one flat colour (`y`, `cb`, `cr`) at
/// `brightness`, with the uniform's ground part `ground` (`BG_UNIFORM_FLOATS` - 8 floats).
fn draw_background(
    gpu: &Gpu,
    (y, cb, cr): (u8, u8, u8),
    brightness: f32,
    ground: [f32; 12],
) -> Vec<u8> {
    use wgpu::util::DeviceExt;
    let (device, queue) = (&gpu.device, &gpu.queue);
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("production background"),
        source: wgpu::ShaderSource::Wgsl(bg_shader().into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba8Unorm,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    let plane = |format, data: &[u8]| {
        device
            .create_texture_with_data(
                queue,
                &wgpu::TextureDescriptor {
                    label: None,
                    size: wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::util::TextureDataOrder::LayerMajor,
                data,
            )
            .create_view(&Default::default())
    };
    let (luma, chroma) = (
        plane(wgpu::TextureFormat::R8Unorm, &[y]),
        plane(wgpu::TextureFormat::Rg8Unorm, &[cb, cr]),
    );
    let mut uniform = [0.0f32; BG_UNIFORM_FLOATS];
    uniform[..8].copy_from_slice(&[0.0, 0.0, 1.0, 1.0, brightness, 1.0, 0.0, 0.0]);
    uniform[8..].copy_from_slice(&ground);
    let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&uniform),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let sampler = device.create_sampler(&Default::default());
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&luma),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(&sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&chroma),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(&luma),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(&chroma),
            },
        ],
    });
    let size = wgpu::Extent3d {
        width: 256,
        height: 128,
        depth_or_array_layers: 1,
    };
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: 256 * 4 * 128,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let view = target.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..4, 0..1);
    }
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256 * 4),
                rows_per_image: None,
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, |result| result.unwrap());
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .unwrap();
    buffer.slice(..).get_mapped_range().unwrap().to_vec()
}

#[test]
fn song_selects_ground_drawn_by_the_background_looks_as_its_shape_over_it_did() {
    let gpu = Gpu::new();
    let (y, cb, cr, brightness) = (180u8, 110u8, 150u8, 0.8f32);
    // The background's colour as its shader works it out (JPEG's YCbCr back to RGB).
    let [yf, cbf, crf] = [y, cb, cr].map(|v| v as f32 / 255.0 - 0.5);
    let yf = yf + 0.5;
    let rgb = [
        yf + 1.402 * crf,
        yf - 0.344136 * cbf - 0.714136 * crf,
        yf + 1.772 * cbf,
    ]
    .map(|v| v.clamp(0.0, 1.0) * brightness);
    let (fill, edge) = ([0.039, 0.047, 0.078, 0.72], 0.6);
    // Its shape over a rect of that colour, as the shapes draw it...
    let mut c = Canvas::<()>::default();
    c.rect(0.0, 0.0, 256.0, 128.0, [rgb[0], rgb[1], rgb[2], 1.0]);
    c.ground_shade([3.0, 2.0], [250.0, 100.0], fill, edge);
    let mut gpu_shapes = Gpu::new();
    let (_, _, shapes) = gpu_shapes.draw(&c.shapes, 1.0);
    // ...and the background drawing it itself (its rect in pixels at 1 px a unit).
    let ground = [
        fill[0], fill[1], fill[2], fill[3], edge, 0.0, 0.0, 0.0, 3.0, 2.0, 253.0, 102.0,
    ];
    let folded = draw_background(&gpu, (y, cb, cr), brightness, ground);
    let worst = shapes
        .iter()
        .zip(&folded)
        .enumerate()
        .filter(|(i, _)| i % 4 != 3)
        .map(|(_, (a, b))| a.abs_diff(*b))
        .max()
        .unwrap_or(0);
    assert!(worst <= 2, "at most rounding apart: {worst}");
    // Without a ground the background is its plain colour.
    let plain = draw_background(&gpu, (y, cb, cr), brightness, [0.0; 12]);
    let want = (rgb[0] * 255.0).round() as i32;
    assert!((plain[(64 * 256 + 128) * 4] as i32 - want).abs() <= 1);
    assert!(folded[(64 * 256 + 128) * 4] < plain[(64 * 256 + 128) * 4]);
}
