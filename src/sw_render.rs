//! Zero-GPU pure CPU 2D software rasterizer for `egui::ClippedPrimitive`.
//!
//! Renders straight into a `softbuffer` Win32 GDI `u32` (`0x00RRGGBB`) surface without
//! loading OpenGL (`opengl32.dll` / `atio6axx.dll` / `nvoglv64.dll`), Direct3D, or Vulkan.
//! Zero GPU driver hooks (`amdihk64.dll`), zero WDDM 3D context switches, zero DirectFlip interference!

use egui::epaint::{ImageData, Mesh, Primitive, TextureId};
use egui::{ClippedPrimitive, Color32, Rect, TexturesDelta};
use std::collections::HashMap;

pub const GRAPH_MAX_SAMPLES: usize = 75;

/// Zero-allocation payload passed via `egui::PaintCallback` for 1-pass L1-cache-sequential
/// oscilloscope rendering directly into the CPU framebuffer.
pub struct OscilloscopePaintData {
    pub plot: Rect,
    pub lim_active: bool,
    pub graph_enabled: bool,
    pub boost_on: bool,
    pub ceil_y: f32,
    pub floor_y: f32,
    pub gate_y: f32,
    pub grid_ys: [f32; 7],
    pub grid_col: Color32,
    pub ceil_col: Color32,
    pub ceil_thick: f32,
    pub floor_col: Color32,
    pub floor_thick: f32,
    pub out_col: Color32,
    pub sample_count: usize,
    pub samples_out_y: [f32; GRAPH_MAX_SAMPLES],
    pub samples_cut_y: [f32; GRAPH_MAX_SAMPLES],
    pub samples_boost_y: [f32; GRAPH_MAX_SAMPLES],
    pub has_cut: bool,
    pub has_boost: bool,
}

struct SwTexture {
    w: usize,
    h: usize,
    /// Premultiplied sRGBA pixels `[r, g, b, a]`.
    pixels: Vec<[u8; 4]>,
}

pub struct CpuEguiRenderer {
    textures: HashMap<TextureId, SwTexture>,
    // Pre-allocated scratch buffers for direct oscilloscope rasterization (zero per-frame allocs)
    col_out_y: Vec<i32>,
    col_cut_y: Vec<i32>,
    col_boost_y: Vec<i32>,
}

impl CpuEguiRenderer {
    pub fn new() -> Self {
        Self {
            textures: HashMap::new(),
            col_out_y: Vec::with_capacity(2048),
            col_cut_y: Vec::with_capacity(2048),
            col_boost_y: Vec::with_capacity(2048),
        }
    }

    pub fn update_textures(&mut self, delta: &TexturesDelta) {
        for (id, image_delta) in &delta.set {
            let (sw, sh, src_pixels) = extract_premul_rgba(&image_delta.image);
            if let Some(pos) = image_delta.pos {
                if let Some(tex) = self.textures.get_mut(id) {
                    let px = pos[0];
                    let py = pos[1];
                    for y in 0..sh {
                        let dy = py + y;
                        if dy >= tex.h {
                            break;
                        }
                        let row_dst = dy * tex.w + px;
                        let row_src = y * sw;
                        let copy_w = sw.min(tex.w.saturating_sub(px));
                        tex.pixels[row_dst..row_dst + copy_w]
                            .copy_from_slice(&src_pixels[row_src..row_src + copy_w]);
                    }
                }
            } else {
                self.textures.insert(
                    *id,
                    SwTexture {
                        w: sw,
                        h: sh,
                        pixels: src_pixels,
                    },
                );
            }
        }
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    /// Clear `fb` (`0x00RRGGBB`, length `width * height`) and rasterize all `primitives`.
    pub fn paint(
        &mut self,
        fb: &mut [u32],
        width: usize,
        height: usize,
        pixels_per_point: f32,
        clear_color: Color32,
        primitives: &[ClippedPrimitive],
    ) {
        let clear_u32 = ((clear_color.r() as u32) << 16)
            | ((clear_color.g() as u32) << 8)
            | (clear_color.b() as u32);
        fb.fill(clear_u32);

        if width == 0 || height == 0 {
            return;
        }

        for cp in primitives {
            let min_x = (cp.clip_rect.min.x * pixels_per_point).floor().max(0.0) as i32;
            let min_y = (cp.clip_rect.min.y * pixels_per_point).floor().max(0.0) as i32;
            let max_x = (cp.clip_rect.max.x * pixels_per_point).ceil().min(width as f32) as i32;
            let max_y = (cp.clip_rect.max.y * pixels_per_point).ceil().min(height as f32) as i32;
            if min_x >= max_x || min_y >= max_y {
                continue;
            }
            match cp.primitive {
                Primitive::Mesh(ref mesh) => {
                    self.draw_mesh(
                        fb,
                        width,
                        pixels_per_point,
                        (min_x, min_y, max_x, max_y),
                        mesh,
                    );
                }
                Primitive::Callback(ref cb) => {
                    if let Some(graph) = cb.callback.downcast_ref::<OscilloscopePaintData>() {
                        self.draw_oscilloscope_direct(
                            fb,
                            width,
                            pixels_per_point,
                            (min_x, min_y, max_x, max_y),
                            graph,
                        );
                    }
                }
            }
        }
    }

    fn draw_oscilloscope_direct(
        &mut self,
        fb: &mut [u32],
        width: usize,
        ppp: f32,
        clip: (i32, i32, i32, i32),
        g: &OscilloscopePaintData,
    ) {
        let (cx0, cy0, cx1, cy1) = clip;
        let px0 = ((g.plot.left() * ppp).round() as i32).max(cx0);
        let py0 = ((g.plot.top() * ppp).round() as i32).max(cy0);
        let px1 = ((g.plot.right() * ppp).round() as i32).min(cx1);
        let py1 = ((g.plot.bottom() * ppp).round() as i32).min(cy1);
        if px0 >= px1 || py0 >= py1 {
            return;
        }
        let plot_w = (px1 - px0) as usize;

        // 1. Horizontal dB grid lines (1px solid SIMD fill)
        let grid_px = color32_to_u32(g.grid_col);
        let grid_thick = (ppp.round() as i32).max(1);
        for &gy in &g.grid_ys {
            let y0 = ((gy * ppp - grid_thick as f32 * 0.5).round() as i32).max(cy0);
            let y1 = (y0 + grid_thick).min(cy1);
            for y in y0..y1 {
                let row = &mut fb[(y as usize) * width..];
                row[px0 as usize..px1 as usize].fill(grid_px);
            }
        }

        // 2. Subtle ceiling & boost zone tints
        let ceil_y_px = (g.ceil_y * ppp).round() as i32;
        let floor_y_px = (g.floor_y * ppp).round() as i32;
        if g.lim_active && ceil_y_px > py0 {
            let ry1 = ceil_y_px.min(py1);
            let (sr, sg, sb, inv_a) = premul_rgba(216, 178, 114, 14);
            for y in py0..ry1 {
                let row = &mut fb[(y as usize) * width..];
                for px in &mut row[px0 as usize..px1 as usize] {
                    *px = blend_premul(*px, sr, sg, sb, inv_a);
                }
            }
        }
        if g.lim_active && g.boost_on {
            let gate_y_px = (g.gate_y * ppp).round() as i32;
            let ry0 = floor_y_px.max(py0);
            let ry1 = gate_y_px.min(py1);
            if ry1 > ry0 {
                let (sr, sg, sb, inv_a) = premul_rgba(90, 184, 201, 12);
                for y in ry0..ry1 {
                    let row = &mut fb[(y as usize) * width..];
                    for px in &mut row[px0 as usize..px1 as usize] {
                        *px = blend_premul(*px, sr, sg, sb, inv_a);
                    }
                }
            }
        }

        // 3. Waveforms: 1-pass L1-cache-sequential row-major fill + anti-aliased polylines
        if g.graph_enabled && g.sample_count >= 2 {
            let sc = g.sample_count.min(GRAPH_MAX_SAMPLES);
            self.col_out_y.resize(plot_w, py1);
            self.col_cut_y.resize(plot_w, py1);
            self.col_boost_y.resize(plot_w, py1);

            let inv_span = (sc - 1) as f32 / (plot_w.saturating_sub(1).max(1) as f32);
            let mut min_active_y = py1;
            for dx in 0..plot_w {
                let pos = dx as f32 * inv_span;
                let idx = (pos as usize).min(sc - 2);
                let frac = pos - idx as f32;

                let yo = ((g.samples_out_y[idx] + (g.samples_out_y[idx + 1] - g.samples_out_y[idx]) * frac) * ppp)
                    .round() as i32;
                let yc = ((g.samples_cut_y[idx] + (g.samples_cut_y[idx + 1] - g.samples_cut_y[idx]) * frac) * ppp)
                    .round() as i32;
                let yb = ((g.samples_boost_y[idx] + (g.samples_boost_y[idx + 1] - g.samples_boost_y[idx]) * frac) * ppp)
                    .round() as i32;

                let yo_c = yo.clamp(py0, py1);
                let yc_c = yc.clamp(py0, py1);
                let yb_c = yb.clamp(py0, py1);

                self.col_out_y[dx] = yo_c;
                self.col_cut_y[dx] = yc_c;
                self.col_boost_y[dx] = yb_c;

                if yo_c < min_active_y {
                    min_active_y = yo_c;
                }
                if g.has_cut && yc_c < min_active_y {
                    min_active_y = yc_c;
                }
            }

            let out_p = premul_rgba(126, 204, 110, 18);
            let boost_p = premul_rgba(90, 184, 201, 32);
            let cut_p = premul_rgba(226, 109, 90, 42);

            let out_ys = &self.col_out_y[..plot_w];
            let cut_ys = &self.col_cut_y[..plot_w];
            let boost_ys = &self.col_boost_y[..plot_w];
            let has_boost = g.has_boost;
            let has_cut = g.has_cut;

            for y in min_active_y..py1 {
                let row = &mut fb[(y as usize) * width + px0 as usize..(y as usize) * width + px1 as usize];
                for dx in 0..plot_w {
                    let yo = out_ys[dx];
                    if y >= yo {
                        let mut px = blend_premul(row[dx], out_p.0, out_p.1, out_p.2, out_p.3);
                        if has_boost && y <= boost_ys[dx] && boost_ys[dx] > yo {
                            px = blend_premul(px, boost_p.0, boost_p.1, boost_p.2, boost_p.3);
                        }
                        row[dx] = px;
                    } else if has_cut && y >= cut_ys[dx] {
                        row[dx] = blend_premul(row[dx], cut_p.0, cut_p.1, cut_p.2, cut_p.3);
                    }
                }
            }

            // Crisp anti-aliased polylines on top
            let dx_px = (px1 - px0) as f32 / (sc - 1) as f32;
            let left_px = px0 as f32;
            if has_boost {
                draw_aa_polyline(
                    fb,
                    width,
                    clip,
                    left_px,
                    dx_px,
                    &g.samples_boost_y[..sc],
                    ppp,
                    (90, 184, 201, 140),
                    1.0 * ppp,
                );
            }
            if has_cut {
                draw_aa_polyline(
                    fb,
                    width,
                    clip,
                    left_px,
                    dx_px,
                    &g.samples_cut_y[..sc],
                    ppp,
                    (226, 109, 90, 180),
                    1.0 * ppp,
                );
            }
            draw_aa_polyline(
                fb,
                width,
                clip,
                left_px,
                dx_px,
                &g.samples_out_y[..sc],
                ppp,
                (g.out_col.r(), g.out_col.g(), g.out_col.b(), g.out_col.a()),
                1.6 * ppp,
            );
        }

        // 4. Crisp dashed ceiling & floor lines (direct SIMD segment fills)
        draw_dashed_hline_direct(
            fb,
            width,
            clip,
            px0,
            px1,
            g.ceil_y * ppp,
            g.ceil_col,
            (g.ceil_thick * ppp).round().max(1.0) as i32,
            (6.0 * ppp).round().max(2.0) as i32,
            (4.0 * ppp).round().max(2.0) as i32,
        );
        draw_dashed_hline_direct(
            fb,
            width,
            clip,
            px0,
            px1,
            g.floor_y * ppp,
            g.floor_col,
            (g.floor_thick * ppp).round().max(1.0) as i32,
            (6.0 * ppp).round().max(2.0) as i32,
            (4.0 * ppp).round().max(2.0) as i32,
        );
    }

    fn draw_mesh(
        &self,
        fb: &mut [u32],
        width: usize,
        ppp: f32,
        clip: (i32, i32, i32, i32),
        mesh: &Mesh,
    ) {
        let tex = self.textures.get(&mesh.texture_id);
        let verts = &mesh.vertices;
        let indices = &mesh.indices;
        let (cx0, cy0, cx1, cy1) = clip;

        let mut i = 0usize;
        while i + 2 < indices.len() {
            // Fast path: detect axis-aligned flat-color untextured quad (2 complementary triangles)
            // Covers panel backgrounds, popups, dividers, slider tracks, and solid tags via SIMD row fill.
            if i + 5 < indices.len() {
                if let Some((qx0, qy0, qx1, qy1, solid_px, sr, sg, sb, sa)) =
                    detect_solid_aligned_quad(verts, &indices[i..i + 6], ppp, tex)
                {
                    let rx0 = qx0.max(cx0);
                    let ry0 = qy0.max(cy0);
                    let rx1 = qx1.min(cx1);
                    let ry1 = qy1.min(cy1);
                    if rx0 < rx1 && ry0 < ry1 {
                        if sa == 255 {
                            for y in ry0..ry1 {
                                let row = &mut fb[(y as usize) * width..];
                                row[rx0 as usize..rx1 as usize].fill(solid_px);
                            }
                        } else if sa > 0 || sr > 0 || sg > 0 || sb > 0 {
                            let inv_a = 255 - sa as u32;
                            for y in ry0..ry1 {
                                let row = &mut fb[(y as usize) * width..];
                                for px in &mut row[rx0 as usize..rx1 as usize] {
                                    *px = blend_premul(*px, sr as u32, sg as u32, sb as u32, inv_a);
                                }
                            }
                        }
                    }
                    i += 6;
                    continue;
                }
            }

            let v0 = verts[indices[i] as usize];
            let v1 = verts[indices[i + 1] as usize];
            let v2 = verts[indices[i + 2] as usize];
            i += 3;

            let x0 = v0.pos.x * ppp;
            let y0 = v0.pos.y * ppp;
            let x1 = v1.pos.x * ppp;
            let y1 = v1.pos.y * ppp;
            let x2 = v2.pos.x * ppp;
            let y2 = v2.pos.y * ppp;

            let area = (x1 - x0) * (y2 - y0) - (y1 - y0) * (x2 - x0);
            if area.abs() < 1e-4 {
                continue;
            }

            // Ensure consistent winding (positive area)
            let (
                (ax, ay, au, av, ac),
                (bx, by, bu, bv, bc),
                (cx, cy, cu, cv, cc),
                area,
            ) = if area > 0.0 {
                (
                    (x0, y0, v0.uv.x, v0.uv.y, v0.color.to_array()),
                    (x1, y1, v1.uv.x, v1.uv.y, v1.color.to_array()),
                    (x2, y2, v2.uv.x, v2.uv.y, v2.color.to_array()),
                    area,
                )
            } else {
                (
                    (x0, y0, v0.uv.x, v0.uv.y, v0.color.to_array()),
                    (x2, y2, v2.uv.x, v2.uv.y, v2.color.to_array()),
                    (x1, y1, v1.uv.x, v1.uv.y, v1.color.to_array()),
                    -area,
                )
            };

            let min_x = (ax.min(bx).min(cx).floor() as i32).max(cx0);
            let min_y = (ay.min(by).min(cy).floor() as i32).max(cy0);
            let max_x = (ax.max(bx).max(cx).ceil() as i32).min(cx1);
            let max_y = (ay.max(by).max(cy).ceil() as i32).min(cy1);
            if min_x >= max_x || min_y >= max_y {
                continue;
            }

            let inv_area = 1.0 / area;

            // Edge derivatives
            let e0_dx = by - cy;
            let e0_dy = cx - bx;
            let e1_dx = cy - ay;
            let e1_dy = ax - cx;
            let e2_dx = ay - by;
            let e2_dy = bx - ax;

            // Top-left tie-breaker bias: top/left edges include w == 0, others require w > 0
            let bias0 = if e0_dx < 0.0 || (e0_dx == 0.0 && e0_dy < 0.0) { 0.0 } else { 1e-5 };
            let bias1 = if e1_dx < 0.0 || (e1_dx == 0.0 && e1_dy < 0.0) { 0.0 } else { 1e-5 };
            let bias2 = if e2_dx < 0.0 || (e2_dx == 0.0 && e2_dy < 0.0) { 0.0 } else { 1e-5 };

            let px_start = min_x as f32 + 0.5;
            let py_start = min_y as f32 + 0.5;

            // Consistent edge function: edge(P, A, B) = (B.x - A.x)*(P.y - A.y) - (B.y - A.y)*(P.x - A.x) >= 0 inside
            let mut w0_row = (cx - bx) * (py_start - by) - (cy - by) * (px_start - bx);
            let mut w1_row = (ax - cx) * (py_start - cy) - (ay - cy) * (px_start - cx);
            let mut w2_row = (bx - ax) * (py_start - ay) - (by - ay) * (px_start - ax);

            let step0_x = -(cy - by);
            let step0_y = cx - bx;
            let step1_x = -(ay - cy);
            let step1_y = ax - cx;
            let step2_x = -(by - ay);
            let step2_y = bx - ax;

            let flat_color = ac == bc && bc == cc;
            let untextured = tex.is_none() || (au == bu && bu == cu && av == bv && bv == cv);

            if flat_color && untextured {
                let tc = if let Some(t) = tex {
                    sample_nearest(t, au, av)
                } else {
                    [255, 255, 255, 255]
                };
                let sr = mul255(ac[0], tc[0]);
                let sg = mul255(ac[1], tc[1]);
                let sb = mul255(ac[2], tc[2]);
                let sa = mul255(ac[3], tc[3]);
                if sa == 0 && sr == 0 && sg == 0 && sb == 0 {
                    continue;
                }
                let opaque = sa == 255;
                let solid_px = ((sr as u32) << 16) | ((sg as u32) << 8) | (sb as u32);
                let inv_a = 255 - sa as u32;

                // Scanline span-clipped rasterizer: computes exact [x_lo, x_hi) per row in O(1),
                // then fills/blends the tight slice with zero per-pixel branching.
                let inv_s0 = if step0_x.abs() > 1e-9 { 1.0 / step0_x } else { 0.0 };
                let inv_s1 = if step1_x.abs() > 1e-9 { 1.0 / step1_x } else { 0.0 };
                let inv_s2 = if step2_x.abs() > 1e-9 { 1.0 / step2_x } else { 0.0 };

                for y in min_y..max_y {
                    let mut lo = min_x;
                    let mut hi = max_x;
                    if clamp_edge_span(&mut lo, &mut hi, min_x, w0_row, step0_x, inv_s0, bias0)
                        && clamp_edge_span(&mut lo, &mut hi, min_x, w1_row, step1_x, inv_s1, bias1)
                        && clamp_edge_span(&mut lo, &mut hi, min_x, w2_row, step2_x, inv_s2, bias2)
                    {
                        let row = &mut fb[(y as usize) * width..];
                        if opaque {
                            row[lo as usize..hi as usize].fill(solid_px);
                        } else {
                            for px in &mut row[lo as usize..hi as usize] {
                                *px = blend_premul(*px, sr as u32, sg as u32, sb as u32, inv_a);
                            }
                        }
                    }
                    w0_row += step0_y;
                    w1_row += step1_y;
                    w2_row += step2_y;
                }
            } else if untextured {
                // Untextured vertex-gradient fast path (skip per-pixel bilinear texture lookup)
                let tc = if let Some(t) = tex {
                    sample_nearest(t, au, av)
                } else {
                    [255, 255, 255, 255]
                };
                for y in min_y..max_y {
                    let mut w0 = w0_row;
                    let mut w1 = w1_row;
                    let mut w2 = w2_row;
                    let row = &mut fb[(y as usize) * width..];
                    for x in min_x..max_x {
                        if w0 >= bias0 && w1 >= bias1 && w2 >= bias2 {
                            let l0 = w0 * inv_area;
                            let l1 = w1 * inv_area;
                            let l2 = w2 * inv_area;
                            let vr = (l0 * ac[0] as f32 + l1 * bc[0] as f32 + l2 * cc[0] as f32).clamp(0.0, 255.0) as u8;
                            let vg = (l0 * ac[1] as f32 + l1 * bc[1] as f32 + l2 * cc[1] as f32).clamp(0.0, 255.0) as u8;
                            let vb = (l0 * ac[2] as f32 + l1 * bc[2] as f32 + l2 * cc[2] as f32).clamp(0.0, 255.0) as u8;
                            let va = (l0 * ac[3] as f32 + l1 * bc[3] as f32 + l2 * cc[3] as f32).clamp(0.0, 255.0) as u8;

                            let sr = mul255(vr, tc[0]) as u32;
                            let sg = mul255(vg, tc[1]) as u32;
                            let sb = mul255(vb, tc[2]) as u32;
                            let sa = mul255(va, tc[3]) as u32;
                            if sa > 0 || sr > 0 || sg > 0 || sb > 0 {
                                let idx = x as usize;
                                if sa == 255 {
                                    row[idx] = (sr << 16) | (sg << 8) | sb;
                                } else {
                                    row[idx] = blend_premul(row[idx], sr, sg, sb, 255 - sa);
                                }
                            }
                        }
                        w0 += step0_x;
                        w1 += step1_x;
                        w2 += step2_x;
                    }
                    w0_row += step0_y;
                    w1_row += step1_y;
                    w2_row += step2_y;
                }
            } else {
                for y in min_y..max_y {
                    let mut w0 = w0_row;
                    let mut w1 = w1_row;
                    let mut w2 = w2_row;
                    let row = &mut fb[(y as usize) * width..];
                    for x in min_x..max_x {
                        if w0 >= bias0 && w1 >= bias1 && w2 >= bias2 {
                            let l0 = w0 * inv_area;
                            let l1 = w1 * inv_area;
                            let l2 = w2 * inv_area;

                            let (vr, vg, vb, va) = if flat_color {
                                (ac[0], ac[1], ac[2], ac[3])
                            } else {
                                (
                                    (l0 * ac[0] as f32 + l1 * bc[0] as f32 + l2 * cc[0] as f32).clamp(0.0, 255.0) as u8,
                                    (l0 * ac[1] as f32 + l1 * bc[1] as f32 + l2 * cc[1] as f32).clamp(0.0, 255.0) as u8,
                                    (l0 * ac[2] as f32 + l1 * bc[2] as f32 + l2 * cc[2] as f32).clamp(0.0, 255.0) as u8,
                                    (l0 * ac[3] as f32 + l1 * bc[3] as f32 + l2 * cc[3] as f32).clamp(0.0, 255.0) as u8,
                                )
                            };

                            let tc = if let Some(t) = tex {
                                let u = l0 * au + l1 * bu + l2 * cu;
                                let v = l0 * av + l1 * bv + l2 * cv;
                                sample_bilinear(t, u, v)
                            } else {
                                [255, 255, 255, 255]
                            };

                            let sr = mul255(vr, tc[0]) as u32;
                            let sg = mul255(vg, tc[1]) as u32;
                            let sb = mul255(vb, tc[2]) as u32;
                            let sa = mul255(va, tc[3]) as u32;
                            if sa > 0 || sr > 0 || sg > 0 || sb > 0 {
                                let idx = x as usize;
                                if sa == 255 {
                                    row[idx] = (sr << 16) | (sg << 8) | sb;
                                } else {
                                    row[idx] = blend_premul(row[idx], sr, sg, sb, 255 - sa);
                                }
                            }
                        }
                        w0 += step0_x;
                        w1 += step1_x;
                        w2 += step2_x;
                    }
                    w0_row += step0_y;
                    w1_row += step1_y;
                    w2_row += step2_y;
                }
            }
        }
    }
}

#[inline(always)]
fn clamp_edge_span(
    lo: &mut i32,
    hi: &mut i32,
    min_x: i32,
    w_row: f32,
    step_x: f32,
    inv_step_x: f32,
    bias: f32,
) -> bool {
    if step_x > 1e-9 {
        let t = (bias - w_row) * inv_step_x;
        let x_min = min_x + t.ceil() as i32;
        if x_min > *lo {
            *lo = x_min;
        }
    } else if step_x < -1e-9 {
        let t = (bias - w_row) * inv_step_x;
        let x_max = min_x + t.floor() as i32 + 1;
        if x_max < *hi {
            *hi = x_max;
        }
    } else if w_row < bias {
        return false;
    }
    *lo < *hi
}

#[inline]
fn detect_solid_aligned_quad(
    verts: &[egui::epaint::Vertex],
    idx6: &[u32],
    ppp: f32,
    tex: Option<&SwTexture>,
) -> Option<(i32, i32, i32, i32, u32, u8, u8, u8, u8)> {
    let v = [
        verts[idx6[0] as usize],
        verts[idx6[1] as usize],
        verts[idx6[2] as usize],
        verts[idx6[3] as usize],
        verts[idx6[4] as usize],
        verts[idx6[5] as usize],
    ];
    let c0 = v[0].color;
    let uv0 = v[0].uv;
    for vt in &v[1..] {
        if vt.color != c0 || vt.uv != uv0 {
            return None;
        }
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    let mut sum_x = 0.0f32;
    let mut sum_y = 0.0f32;
    for vt in &v {
        let px = vt.pos.x * ppp;
        let py = vt.pos.y * ppp;
        if px < min_x { min_x = px; }
        if px > max_x { max_x = px; }
        if py < min_y { min_y = py; }
        if py > max_y { max_y = py; }
        sum_x += px;
        sum_y += py;
    }
    let eps = 1e-3;
    for vt in &v {
        let px = vt.pos.x * ppp;
        let py = vt.pos.y * ppp;
        if (px - min_x).abs() > eps && (px - max_x).abs() > eps {
            return None;
        }
        if (py - min_y).abs() > eps && (py - max_y).abs() > eps {
            return None;
        }
    }
    // 2 complementary halves of [min_x,max_x]x[min_y,max_y] have vertex sum == 3*(min+max)
    // and cross-product magnitude (2 * triangle_area) == rect_area for each triangle.
    if (sum_x - 3.0 * (min_x + max_x)).abs() > 0.05 || (sum_y - 3.0 * (min_y + max_y)).abs() > 0.05 {
        return None;
    }
    let rect_area = (max_x - min_x) * (max_y - min_y);
    if rect_area < 1e-3 {
        return None;
    }
    let twice_area0 = ((v[1].pos.x - v[0].pos.x) * (v[2].pos.y - v[0].pos.y)
        - (v[1].pos.y - v[0].pos.y) * (v[2].pos.x - v[0].pos.x))
        .abs()
        * ppp
        * ppp;
    let twice_area1 = ((v[4].pos.x - v[3].pos.x) * (v[5].pos.y - v[3].pos.y)
        - (v[4].pos.y - v[3].pos.y) * (v[5].pos.x - v[3].pos.x))
        .abs()
        * ppp
        * ppp;
    let area_tol = rect_area * 1e-3 + 0.1;
    if (twice_area0 - rect_area).abs() > area_tol || (twice_area1 - rect_area).abs() > area_tol {
        return None;
    }

    let tc = if let Some(t) = tex {
        sample_nearest(t, uv0.x, uv0.y)
    } else {
        [255, 255, 255, 255]
    };
    let ac = c0.to_array();
    let sr = mul255(ac[0], tc[0]);
    let sg = mul255(ac[1], tc[1]);
    let sb = mul255(ac[2], tc[2]);
    let sa = mul255(ac[3], tc[3]);
    let solid_px = ((sr as u32) << 16) | ((sg as u32) << 8) | (sb as u32);
    let qx0 = (min_x - 0.5).ceil() as i32;
    let qy0 = (min_y - 0.5).ceil() as i32;
    let qx1 = (max_x - 0.5).ceil() as i32;
    let qy1 = (max_y - 0.5).ceil() as i32;
    Some((qx0, qy0, qx1, qy1, solid_px, sr, sg, sb, sa))
}

#[allow(clippy::too_many_arguments)]
fn draw_dashed_hline_direct(
    fb: &mut [u32],
    width: usize,
    clip: (i32, i32, i32, i32),
    x0: i32,
    x1: i32,
    y_center: f32,
    col: Color32,
    thick: i32,
    dash: i32,
    gap: i32,
) {
    let (cx0, cy0, cx1, cy1) = clip;
    let y0 = ((y_center - thick as f32 * 0.5).round() as i32).max(cy0);
    let y1 = (y0 + thick).min(cy1);
    if y0 >= y1 {
        return;
    }
    let solid = color32_to_u32(col);
    let mut x = x0;
    let step = (dash + gap).max(2);
    while x < x1 {
        let sx0 = x.max(cx0);
        let sx1 = (x + dash).min(x1).min(cx1);
        if sx0 < sx1 {
            for y in y0..y1 {
                let row = &mut fb[(y as usize) * width..];
                row[sx0 as usize..sx1 as usize].fill(solid);
            }
        }
        x += step;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_aa_polyline(
    fb: &mut [u32],
    width: usize,
    clip: (i32, i32, i32, i32),
    left_px: f32,
    dx_px: f32,
    ys_logical: &[f32],
    ppp: f32,
    rgba: (u8, u8, u8, u8),
    thickness: f32,
) {
    if ys_logical.len() < 2 || rgba.3 == 0 {
        return;
    }
    let (cx0, cy0, cx1, cy1) = clip;
    let half_w = (thickness * 0.5).max(0.5);
    let pad = half_w + 1.0;

    for i in 0..ys_logical.len() - 1 {
        let x0 = left_px + i as f32 * dx_px;
        let y0 = ys_logical[i] * ppp;
        let x1 = left_px + (i + 1) as f32 * dx_px;
        let y1 = ys_logical[i + 1] * ppp;

        let seg_dx = x1 - x0;
        let seg_dy = y1 - y0;
        let len_sq = seg_dx * seg_dx + seg_dy * seg_dy;
        if len_sq < 1e-6 {
            continue;
        }
        let inv_len_sq = 1.0 / len_sq;

        let min_x = ((x0.min(x1) - pad).floor() as i32).max(cx0);
        let max_x = ((x0.max(x1) + pad).ceil() as i32).min(cx1);
        let min_y = ((y0.min(y1) - pad).floor() as i32).max(cy0);
        let max_y = ((y0.max(y1) + pad).ceil() as i32).min(cy1);

        let steep = seg_dy.abs() > 1e-3;
        let inv_dy = if steep { seg_dx / seg_dy } else { 0.0 };
        let rx_band = if steep {
            pad * (len_sq.sqrt() / seg_dy.abs()) + 1.0
        } else {
            (max_x - min_x) as f32
        };

        for y in min_y..max_y {
            let py = y as f32 + 0.5;
            let (row_x0, row_x1) = if steep {
                let x_at_y = x0 + (py - y0) * inv_dy;
                (
                    ((x_at_y - rx_band).floor() as i32).max(min_x),
                    ((x_at_y + rx_band).ceil() as i32).min(max_x),
                )
            } else {
                (min_x, max_x)
            };
            if row_x0 >= row_x1 {
                continue;
            }
            let row = &mut fb[(y as usize) * width..];
            for x in row_x0..row_x1 {
                let px = x as f32 + 0.5;
                let t = ((px - x0) * seg_dx + (py - y0) * seg_dy) * inv_len_sq;
                let tc = t.clamp(0.0, 1.0);
                let nx = x0 + seg_dx * tc;
                let ny = y0 + seg_dy * tc;
                let dist = ((px - nx) * (px - nx) + (py - ny) * (py - ny)).sqrt();
                let cov = (half_w + 0.5 - dist).clamp(0.0, 1.0);
                if cov > 0.01 {
                    let a = ((rgba.3 as f32) * cov).round() as u8;
                    if a > 0 {
                        let sr = mul255(rgba.0, a) as u32;
                        let sg = mul255(rgba.1, a) as u32;
                        let sb = mul255(rgba.2, a) as u32;
                        let idx = x as usize;
                        if a == 255 {
                            row[idx] = (sr << 16) | (sg << 8) | sb;
                        } else {
                            row[idx] = blend_premul(row[idx], sr, sg, sb, 255 - a as u32);
                        }
                    }
                }
            }
        }
    }
}

#[inline(always)]
fn color32_to_u32(c: Color32) -> u32 {
    ((c.r() as u32) << 16) | ((c.g() as u32) << 8) | (c.b() as u32)
}

#[inline(always)]
fn premul_rgba(r: u8, g: u8, b: u8, a: u8) -> (u32, u32, u32, u32) {
    let c = Color32::from_rgba_unmultiplied(r, g, b, a).to_array();
    (c[0] as u32, c[1] as u32, c[2] as u32, 255 - c[3] as u32)
}

/// Bit-exact `(a * b + 127) / 255` without integer division.
#[inline(always)]
fn mul255(a: u8, b: u8) -> u8 {
    let t = (a as u32) * (b as u32) + 128;
    ((t + (t >> 8)) >> 8) as u8
}

#[inline(always)]
fn blend_premul(dst: u32, sr: u32, sg: u32, sb: u32, inv_a: u32) -> u32 {
    let dr = (dst >> 16) & 0xFF;
    let dg = (dst >> 8) & 0xFF;
    let db = dst & 0xFF;
    let tr = dr * inv_a + 128;
    let tg = dg * inv_a + 128;
    let tb = db * inv_a + 128;
    let or = (sr + ((tr + (tr >> 8)) >> 8)).min(255);
    let og = (sg + ((tg + (tg >> 8)) >> 8)).min(255);
    let ob = (sb + ((tb + (tb >> 8)) >> 8)).min(255);
    (or << 16) | (og << 8) | ob
}

#[inline]
fn sample_nearest(tex: &SwTexture, u: f32, v: f32) -> [u8; 4] {
    let x = ((u * tex.w as f32).floor() as isize).clamp(0, tex.w as isize - 1) as usize;
    let y = ((v * tex.h as f32).floor() as isize).clamp(0, tex.h as isize - 1) as usize;
    tex.pixels[y * tex.w + x]
}

#[inline]
fn sample_bilinear(tex: &SwTexture, u: f32, v: f32) -> [u8; 4] {
    let fx = u * tex.w as f32 - 0.5;
    let fy = v * tex.h as f32 - 0.5;
    let x0 = fx.floor() as isize;
    let y0 = fy.floor() as isize;
    let tx = (fx - x0 as f32).clamp(0.0, 1.0);
    let ty = (fy - y0 as f32).clamp(0.0, 1.0);

    let max_x = tex.w as isize - 1;
    let max_y = tex.h as isize - 1;
    let ix0 = x0.clamp(0, max_x) as usize;
    let iy0 = y0.clamp(0, max_y) as usize;
    let ix1 = (x0 + 1).clamp(0, max_x) as usize;
    let iy1 = (y0 + 1).clamp(0, max_y) as usize;

    let c00 = tex.pixels[iy0 * tex.w + ix0];
    let c10 = tex.pixels[iy0 * tex.w + ix1];
    let c01 = tex.pixels[iy1 * tex.w + ix0];
    let c11 = tex.pixels[iy1 * tex.w + ix1];

    let wx0 = ((1.0 - tx) * 256.0) as u32;
    let wx1 = 256 - wx0;
    let wy0 = ((1.0 - ty) * 256.0) as u32;
    let wy1 = 256 - wy0;

    let w00 = wx0 * wy0;
    let w10 = wx1 * wy0;
    let w01 = wx0 * wy1;
    let w11 = wx1 * wy1;

    let interp = |ch: usize| -> u8 {
        ((c00[ch] as u32 * w00
            + c10[ch] as u32 * w10
            + c01[ch] as u32 * w01
            + c11[ch] as u32 * w11
            + 32768)
            >> 16) as u8
    };
    [interp(0), interp(1), interp(2), interp(3)]
}

fn extract_premul_rgba(img: &ImageData) -> (usize, usize, Vec<[u8; 4]>) {
    match img {
        ImageData::Color(c) => (
            c.width(),
            c.height(),
            c.pixels.iter().map(|p| p.to_array()).collect(),
        ),
        ImageData::Font(f) => (
            f.width(),
            f.height(),
            f.srgba_pixels(None).map(|p| p.to_array()).collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::Vertex;
    use egui::{pos2, Pos2};

    #[test]
    fn test_mul255_exact_for_all_pairs() {
        for a in 0u16..=255 {
            for b in 0u16..=255 {
                let expected = ((a as u32 * b as u32 + 127) / 255) as u8;
                assert_eq!(mul255(a as u8, b as u8), expected, "mismatch at ({a}, {b})");
            }
        }
    }

    #[test]
    fn test_detect_solid_aligned_quad_hits_valid_and_rejects_invalid() {
        let col = Color32::from_rgb(0x20, 0x30, 0x40);
        let uv = Pos2::ZERO;
        let verts = vec![
            Vertex { pos: pos2(10.0, 20.0), uv, color: col },
            Vertex { pos: pos2(110.0, 20.0), uv, color: col },
            Vertex { pos: pos2(110.0, 70.0), uv, color: col },
            Vertex { pos: pos2(10.0, 70.0), uv, color: col },
        ];

        // Valid 2 complementary triangles covering [10,110]x[20,70]
        let valid_idx = [0u32, 1, 2, 0, 2, 3];
        let hit = detect_solid_aligned_quad(&verts, &valid_idx, 1.5, None);
        assert!(hit.is_some(), "valid axis-aligned quad MUST hit fast path!");
        let (qx0, qy0, qx1, qy1, px, _, _, _, sa) = hit.unwrap();
        assert_eq!((qx0, qy0, qx1, qy1), (15, 30, 165, 105));
        assert_eq!(px, 0x00203040);
        assert_eq!(sa, 255);

        // Duplicate triangle (not complementary halves) MUST be rejected
        let dup_idx = [0u32, 1, 2, 0, 1, 2];
        assert!(detect_solid_aligned_quad(&verts, &dup_idx, 1.0, None).is_none());

        // Overlapping halves MUST be rejected
        let ov_idx = [0u32, 1, 2, 1, 2, 3];
        assert!(detect_solid_aligned_quad(&verts, &ov_idx, 1.0, None).is_none());
    }

    #[test]
    fn test_oscilloscope_direct_render_benchmark_and_pixels() {
        use std::sync::Arc;
        use std::time::Instant;

        let mut renderer = CpuEguiRenderer::new();
        for (label, w, h) in [("780x490", 780usize, 490usize), ("1920x1080", 1920usize, 1080usize)] {
            let mut fb = vec![0u32; w * h];
            let plot = Rect::from_min_max(pos2(58.0, 80.0), pos2(w as f32 - 30.0, h as f32 - 220.0));
            let top = plot.top();
            let bot = plot.bottom();
            let span = bot - top;

            // Wildly fluctuating waveform (worst case: steep cut spikes + boost valleys)
            let mut out_y = [bot; GRAPH_MAX_SAMPLES];
            let mut cut_y = [bot; GRAPH_MAX_SAMPLES];
            let mut boost_y = [bot; GRAPH_MAX_SAMPLES];
            for i in 0..GRAPH_MAX_SAMPLES {
                if i % 3 == 0 {
                    // Gunshot cut spike
                    out_y[i] = top + span * 0.32;
                    cut_y[i] = top + span * 0.04;
                    boost_y[i] = out_y[i];
                } else {
                    // Quiet boosted valley
                    out_y[i] = top + span * 0.58;
                    cut_y[i] = out_y[i];
                    boost_y[i] = top + span * 0.85;
                }
            }
            let mut grid_ys = [0.0f32; 7];
            for (i, gy) in grid_ys.iter_mut().enumerate() {
                *gy = top + span * (i as f32 / 6.0);
            }

            let data = Arc::new(OscilloscopePaintData {
                plot,
                lim_active: true,
                graph_enabled: true,
                boost_on: true,
                ceil_y: top + span * 0.32,
                floor_y: top + span * 0.55,
                gate_y: top + span * 0.96,
                grid_ys,
                grid_col: Color32::from_rgb(0x1b, 0x21, 0x1c),
                ceil_col: Color32::from_rgb(0xd8, 0xb2, 0x72),
                ceil_thick: 1.4,
                floor_col: Color32::from_rgb(0x5a, 0xb8, 0xc9),
                floor_thick: 1.4,
                out_col: Color32::from_rgb(0x7e, 0xcc, 0x6e),
                sample_count: GRAPH_MAX_SAMPLES,
                samples_out_y: out_y,
                samples_cut_y: cut_y,
                samples_boost_y: boost_y,
                has_cut: true,
                has_boost: true,
            });
            let prims = vec![ClippedPrimitive {
                clip_rect: plot,
                primitive: Primitive::Callback(egui::PaintCallback {
                    rect: plot,
                    callback: data,
                }),
            }];

            // Warmup + timed run
            renderer.paint(&mut fb, w, h, 1.0, Color32::from_rgb(0x11, 0x14, 0x12), &prims);
            let iters = 30u32;
            let t0 = Instant::now();
            for _ in 0..iters {
                renderer.paint(&mut fb, w, h, 1.0, Color32::from_rgb(0x11, 0x14, 0x12), &prims);
            }
            let ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;
            let core_pct_15fps = ms * 15.0 / 10.0; // (ms * 15 / 1000) * 100
            println!("[BENCH] {label}: {ms:.2} ms/frame (~{core_pct_15fps:.2}% of 1 core @ 15 FPS)");

            // Verify non-background pixels were actually drawn in the plot region
            let bg = 0x00111412u32;
            assert!(fb.iter().any(|&px| px != bg), "{label} rendered blank framebuffer");
        }
    }
}
