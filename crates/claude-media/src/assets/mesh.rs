//! Looks at a finished 3D model (`.glb`): how many triangles, whether it fell to pieces or came out flat, and a small picture from
//! four sides, so Claude sees what it got.

use image::{DynamicImage, Rgb, RgbImage};
use serde_json::Value;
use std::collections::HashMap;

/// One side of the four in the picture.
const VIEW: u32 = 256;

pub struct Mesh {
    points: Vec<[f32; 3]>,
    uvs: Vec<[f32; 2]>,
    faces: Vec<[u32; 3]>,
    texture: Option<RgbImage>,
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// The two parts of the file: what is in it, and the data.
fn parts(file: &[u8]) -> Option<(Value, &[u8])> {
    if file.get(..4)? != b"glTF" {
        return None;
    }
    let head = number(file, 12)? as usize;
    let json = serde_json::from_slice(file.get(20..20_usize.checked_add(head)?)?).ok()?;
    let at = 20 + head;
    let size = number(file, at)? as usize;
    Some((json, file.get(at + 8..(at + 8).checked_add(size)?)?))
}

fn view<'a>(json: &Value, data: &'a [u8], index: &Value) -> Option<(&'a [u8], Option<usize>)> {
    let view = &json["bufferViews"][index.as_u64()? as usize];
    let from = view["byteOffset"].as_u64().unwrap_or(0) as usize;
    let size = view["byteLength"].as_u64()? as usize;
    Some((data.get(from..from.checked_add(size)?)?, view["byteStride"].as_u64().map(|n| n as usize)))
}

/// Every entry of an accessor, as the bytes of `parts` numbers.
fn entries<'a>(json: &Value, data: &'a [u8], index: &Value, parts: usize) -> Option<(Vec<&'a [u8]>, u64)> {
    let a = &json["accessors"][index.as_u64()? as usize];
    let kind = a["componentType"].as_u64()?;
    let each = parts
        * match kind {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            _ => 4,
        };
    let (bytes, stride) = view(json, data, &a["bufferView"])?;
    let bytes = bytes.get(a["byteOffset"].as_u64().unwrap_or(0) as usize..)?;
    let count = a["count"].as_u64()? as usize;
    let stride = stride.unwrap_or(each).max(1);
    let all = (0..count.min(bytes.len())).map(|i| bytes.get(i * stride..i * stride + each));
    Some((all.collect::<Option<Vec<_>>>()?, kind))
}

fn float(bytes: &[u8], n: usize) -> f32 {
    bytes.get(n * 4..n * 4 + 4).and_then(|b| b.try_into().ok()).map_or(0.0, f32::from_le_bytes)
}

impl Mesh {
    pub fn read(file: &[u8]) -> Result<Mesh, String> {
        Mesh::try_read(file).ok_or_else(|| "The 3D model can't be read.".into())
    }

    fn try_read(file: &[u8]) -> Option<Mesh> {
        let (json, data) = parts(file)?;
        let mut mesh = Mesh { points: Vec::new(), uvs: Vec::new(), faces: Vec::new(), texture: None };
        let of_all = json["meshes"].as_array()?.iter().filter_map(|m| m["primitives"].as_array()).flatten();
        for p in of_all {
            let first = mesh.points.len() as u32;
            let (points, _) = entries(&json, data, &p["attributes"]["POSITION"], 3)?;
            mesh.points.extend(points.iter().map(|b| [float(b, 0), float(b, 1), float(b, 2)]));
            let uvs = entries(&json, data, &p["attributes"]["TEXCOORD_0"], 2).filter(|u| u.1 == 5126);
            mesh.uvs.extend(uvs.iter().flat_map(|u| u.0.iter()).map(|b| [float(b, 0), float(b, 1)]));
            mesh.uvs.resize(mesh.points.len(), [0.0; 2]);
            let order: Vec<u32> = match entries(&json, data, &p["indices"], 1) {
                Some((list, _)) => list.iter().map(|b| b.iter().rev().fold(0, |n, b| n << 8 | u32::from(*b))).collect(),
                None => (0..points.len() as u32).collect(),
            };
            let inside = |f: &[u32; 3]| f.iter().all(|i| (*i as usize) < points.len());
            let faces = order.as_chunks::<3>().0.iter().copied().filter(inside);
            mesh.faces.extend(faces.map(|f| f.map(|i| i + first)));
            if mesh.texture.is_none() {
                mesh.texture = color(&json, data, &p["material"]);
            }
        }
        (!mesh.faces.is_empty()).then_some(mesh)
    }

    fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in self.faces.iter().flatten().map(|i| self.points[*i as usize]) {
            for n in 0..3 {
                (low[n], high[n]) = (low[n].min(p[n]), high[n].max(p[n]));
            }
        }
        (low, high)
    }

    /// Triangles of every loose piece, the largest first. Points at one place count as one: textures split them.
    fn pieces(&self) -> Vec<usize> {
        let mut same: HashMap<[u32; 3], usize> = HashMap::new();
        let ids: Vec<usize> =
            self.points.iter().enumerate().map(|(i, p)| *same.entry(p.map(f32::to_bits)).or_insert(i)).collect();
        let mut up: Vec<usize> = (0..self.points.len()).collect();
        fn top(up: &mut [usize], mut i: usize) -> usize {
            while up[i] != i {
                up[i] = up[up[i]];
                i = up[i];
            }
            i
        }
        for f in &self.faces {
            let first = top(&mut up, ids[f[0] as usize]);
            for i in &f[1..] {
                let other = top(&mut up, ids[*i as usize]);
                up[other] = first;
            }
        }
        let mut count: HashMap<usize, usize> = HashMap::new();
        for f in &self.faces {
            *count.entry(top(&mut up, ids[f[0] as usize])).or_default() += 1;
        }
        let mut all: Vec<usize> = count.into_values().collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all
    }

    /// What Claude has to know: the numbers, and what looks wrong.
    pub fn about(&self) -> String {
        let (low, high) = self.bounds();
        let size = [0, 1, 2].map(|n| high[n] - low[n]);
        let mut text = format!(
            "{} triangles, {:.2} x {:.2} x {:.2} (width, height, depth), {}",
            self.faces.len(),
            size[0],
            size[1],
            size[2],
            if self.texture.is_some() { "with textures" } else { "WITHOUT textures" }
        );
        let pieces = self.pieces();
        let loose = self.faces.len() - pieces[0];
        if loose * 10 > self.faces.len() {
            text += &format!(
                ". CHECK: it is in {} loose pieces, {}% of it off the largest",
                pieces.len(),
                loose * 100 / self.faces.len()
            );
        }
        let (thin, long) = (size.iter().copied().fold(f32::MAX, f32::min), size.iter().copied().fold(0.0, f32::max));
        if thin < long * 0.04 {
            text += ". CHECK: it is nearly flat";
        }
        text
    }

    /// From the front, the right, the back, and from above at an angle.
    pub fn picture(&self) -> DynamicImage {
        let (low, high) = self.bounds();
        let middle = [0, 1, 2].map(|n| (low[n] + high[n]) / 2.0);
        let half = (0..3).map(|n| (high[n] - low[n]).powi(2)).sum::<f32>().sqrt() / 2.0;
        let scale = VIEW as f32 * 0.48 / half.max(1e-6);
        let mut sheet = RgbImage::from_pixel(VIEW * 2, VIEW * 2, Rgb([58, 60, 66]));
        for (n, (turn, tilt)) in [(0.0_f32, 0.0_f32), (90.0, 0.0), (180.0, 0.0), (35.0, 30.0)].into_iter().enumerate() {
            let (x, y) = (n as u32 % 2 * VIEW, n as u32 / 2 * VIEW);
            self.draw(&mut sheet, (x, y), middle, scale, (turn.to_radians(), tilt.to_radians()));
        }
        sheet.into()
    }

    fn draw(&self, to: &mut RgbImage, at: (u32, u32), middle: [f32; 3], scale: f32, (turn, tilt): (f32, f32)) {
        let mut depth = vec![f32::MIN; (VIEW * VIEW) as usize];
        // glTF: Y is up, and the front looks along Z. The camera goes round it.
        let seen = self.points.iter().map(|p| {
            let [x, y, z] = [0, 1, 2].map(|n| p[n] - middle[n]);
            let (x, z) = (x * turn.cos() - z * turn.sin(), x * turn.sin() + z * turn.cos());
            let (y, z) = (y * tilt.cos() - z * tilt.sin(), y * tilt.sin() + z * tilt.cos());
            [VIEW as f32 / 2.0 + x * scale, VIEW as f32 / 2.0 - y * scale, z * scale]
        });
        let seen: Vec<[f32; 3]> = seen.collect();
        for f in &self.faces {
            let [a, b, c] = f.map(|i| seen[i as usize]);
            let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
            if area.abs() < 1e-9 || !area.is_finite() {
                continue;
            }
            // How far it is turned to the camera, from its own plane.
            let (u, v) = ([0, 1, 2].map(|n| b[n] - a[n]), [0, 1, 2].map(|n| c[n] - a[n]));
            let normal = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
            let light = normal[2].abs() / normal.iter().map(|n| n * n).sum::<f32>().sqrt().max(1e-12);
            let light = 0.35 + 0.65 * light;
            let uv = f.map(|i| self.uvs[i as usize]);
            let edge = |n: usize, most: bool| {
                let all = [a[n], b[n], c[n]];
                let v = if most {
                    all.iter().copied().fold(f32::MIN, f32::max).ceil()
                } else {
                    all.iter().copied().fold(f32::MAX, f32::min).floor()
                };
                v.clamp(0.0, VIEW as f32 - 1.0) as u32
            };
            for y in edge(1, false)..=edge(1, true) {
                for x in edge(0, false)..=edge(0, true) {
                    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                    let v = ((px - a[0]) * (c[1] - a[1]) - (py - a[1]) * (c[0] - a[0])) / area;
                    let w = ((b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0])) / area;
                    let u = 1.0 - v - w;
                    if u < 0.0 || v < 0.0 || w < 0.0 {
                        continue;
                    }
                    let z = u * a[2] + v * b[2] + w * c[2];
                    let place = &mut depth[(y * VIEW + x) as usize];
                    if z <= *place {
                        continue;
                    }
                    *place = z;
                    let color = self.texture.as_ref().map_or([190, 190, 190], |t| {
                        let part = |n: usize, side: u32| {
                            let s = (u * uv[0][n] + v * uv[1][n] + w * uv[2][n]).rem_euclid(1.0);
                            ((s * side as f32) as u32).min(side - 1)
                        };
                        t[(part(0, t.width()), part(1, t.height()))].0
                    });
                    to[(at.0 + x, at.1 + y)] = Rgb(color.map(|c| (f32::from(c) * light) as u8));
                }
            }
        }
    }
}

/// The picture with the colors.
fn color(json: &Value, data: &[u8], material: &Value) -> Option<RgbImage> {
    let base = &json["materials"][material.as_u64()? as usize]["pbrMetallicRoughness"]["baseColorTexture"];
    let texture = &json["textures"][base["index"].as_u64()? as usize];
    let source = texture["source"].as_u64().or(texture["extensions"]["EXT_texture_webp"]["source"].as_u64())?;
    let (bytes, _) = view(json, data, &json["images"][source as usize]["bufferView"])?;
    let image = image::load_from_memory(bytes).ok()?.into_rgb8();
    (image.width() > 0 && image.height() > 0).then_some(image)
}
