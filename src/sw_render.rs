//! Zero-GPU pure CPU 2D software rasterizer for `egui::ClippedPrimitive::Mesh`.
//!
//! Renders straight into a `softbuffer` Win32 GDI `u32` (`0x00RRGGBB`) surface without
//! loading OpenGL (`opengl32.dll` / `atio6axx.dll` / `nvoglv64.dll`), Direct3D, or Vulkan.
//! Zero GPU driver hooks (`amdihk64.dll`), zero WDDM 3D context switches, zero DirectFlip interference!

use egui::epaint::{ImageData, Mesh, Primitive, TextureId};
use egui::{ClippedPrimitive, Color32, TexturesDelta};
use std::collections::HashMap;

struct SwTexture {
    w: usize,
    h: usize,
    /// Premultiplied sRGBA pixels `[r, g, b, a]`.
    pixels: Vec<[u8; 4]>,
}

pub struct CpuEguiRenderer {
    textures: HashMap<TextureId, SwTexture>,
}

impl CpuEguiRenderer {
    pub fn new() -> Self {
        Self {
            textures: HashMap::new(),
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
        &self,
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
            if let Primitive::Mesh(ref mesh) = cp.primitive {
                self.draw_mesh(
                    fb,
                    width,
                    pixels_per_point,
                    (min_x, min_y, max_x, max_y),
                    mesh,
                );
            }
        }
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

            // Top-left tie-breaker bias so adjacent triangles never overlap or leave 1px cracks
            let bias0 = if e0_dx < 0.0 || (e0_dx == 0.0 && e0_dy < 0.0) { 0.0 } else { -1e-5 };
            let bias1 = if e1_dx < 0.0 || (e1_dx == 0.0 && e1_dy < 0.0) { 0.0 } else { -1e-5 };
            let bias2 = if e2_dx < 0.0 || (e2_dx == 0.0 && e2_dy < 0.0) { 0.0 } else { -1e-5 };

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

                for y in min_y..max_y {
                    let mut w0 = w0_row;
                    let mut w1 = w1_row;
                    let mut w2 = w2_row;
                    let row = &mut fb[(y as usize) * width..];
                    for x in min_x..max_x {
                        if w0 >= bias0 && w1 >= bias1 && w2 >= bias2 {
                            let idx = x as usize;
                            if opaque {
                                row[idx] = solid_px;
                            } else {
                                row[idx] = blend_premul(row[idx], sr as u32, sg as u32, sb as u32, inv_a);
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
    // 2 complementary halves of [min_x,max_x]x[min_y,max_y] have vertex sum == 3*(min+max) and area == 0.5*rect each
    if (sum_x - 3.0 * (min_x + max_x)).abs() > 0.05 || (sum_y - 3.0 * (min_y + max_y)).abs() > 0.05 {
        return None;
    }
    let rect_area = (max_x - min_x) * (max_y - min_y);
    if rect_area < 1e-3 {
        return None;
    }
    let half_area = rect_area * 0.5;
    let area0 = ((v[1].pos.x - v[0].pos.x) * (v[2].pos.y - v[0].pos.y)
        - (v[1].pos.y - v[0].pos.y) * (v[2].pos.x - v[0].pos.x))
        .abs()
        * ppp
        * ppp;
    let area1 = ((v[4].pos.x - v[3].pos.x) * (v[5].pos.y - v[3].pos.y)
        - (v[4].pos.y - v[3].pos.y) * (v[5].pos.x - v[3].pos.x))
        .abs()
        * ppp
        * ppp;
    let area_tol = half_area * 1e-3 + 0.05;
    if (area0 - half_area).abs() > area_tol || (area1 - half_area).abs() > area_tol {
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

#[inline(always)]
fn mul255(a: u8, b: u8) -> u8 {
    (((a as u32) * (b as u32) + 127) / 255) as u8
}

#[inline(always)]
fn blend_premul(dst: u32, sr: u32, sg: u32, sb: u32, inv_a: u32) -> u32 {
    let dr = (dst >> 16) & 0xFF;
    let dg = (dst >> 8) & 0xFF;
    let db = dst & 0xFF;
    let or = (sr + ((dr * inv_a + 127) / 255)).min(255);
    let og = (sg + ((dg * inv_a + 127) / 255)).min(255);
    let ob = (sb + ((db * inv_a + 127) / 255)).min(255);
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
