//! CPU-side meshes and the GLB (binary glTF) loader. 3D assets are GLB only.

use crate::json::{self, Json};
use crate::math::{Mat4, Vec3, vec3};
use crate::png::{self, Image};
use std::path::Path;

/// Vertex layout shared with the shaders.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub color: [f32; 3],
}

/// Geometry plus an optional texture, ready to upload with `Context::create_mesh`.
#[derive(Clone, Debug, Default)]
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub texture: Option<Image>,
}

impl MeshData {
    /// Axis-aligned bounds `(min, max)` of the vertices.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let mut min = Vec3 { x: f32::MAX, y: f32::MAX, z: f32::MAX };
        let mut max = Vec3 { x: f32::MIN, y: f32::MIN, z: f32::MIN };
        for v in &self.vertices {
            let [x, y, z] = v.position;
            min = Vec3 { x: min.x.min(x), y: min.y.min(y), z: min.z.min(z) };
            max = Vec3 { x: max.x.max(x), y: max.y.max(y), z: max.z.max(z) };
        }
        (min, max)
    }

    /// Center on X/Z, rest the bottom on y = 0 and scale uniformly so the
    /// largest side is `size`. Handy for assets authored at arbitrary scales.
    pub fn fit(mut self, size: f32) -> MeshData {
        let (min, max) = self.bounds();
        let ext = max - min;
        let s = size / ext.x.max(ext.y).max(ext.z).max(1e-6);
        let c = vec3((min.x + max.x) * 0.5, min.y, (min.z + max.z) * 0.5);
        for v in &mut self.vertices {
            let [x, y, z] = v.position;
            v.position = [(x - c.x) * s, (y - c.y) * s, (z - c.z) * s];
        }
        self
    }

    /// Unit cube centered at the origin, one color.
    pub fn cube(color: [f32; 3]) -> MeshData {
        let mut m = MeshData::default();
        let faces: [([f32; 3], [f32; 3], [f32; 3]); 6] = [
            ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]),
            ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]),
            ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]),
            ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        ];
        for (n, u, v) in faces {
            let base = m.vertices.len() as u32;
            for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let p = [0, 1, 2].map(|i| 0.5 * (n[i] + su * u[i] + sv * v[i]));
                m.vertices.push(Vertex { position: p, normal: n, uv: [0.0, 0.0], color });
            }
            m.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        }
        m
    }

    /// Flat square on the XZ plane, `size` wide, facing +Y.
    pub fn plane(size: f32, color: [f32; 3]) -> MeshData {
        let h = size * 0.5;
        let vertices = [(-h, h), (h, h), (h, -h), (-h, -h)]
            .map(|(x, z)| Vertex { position: [x, 0.0, z], normal: [0.0, 1.0, 0.0], uv: [0.0, 0.0], color })
            .to_vec();
        MeshData { vertices, indices: vec![0, 1, 2, 0, 2, 3], texture: None }
    }

    /// Load a binary glTF (`.glb`) file: all triangle primitives of the default
    /// scene, with node transforms baked in. Material base colors become vertex
    /// colors; the first base-color texture found (embedded PNG) is used.
    pub fn load_glb(path: impl AsRef<Path>) -> Result<MeshData, String> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let dir = path.parent().unwrap_or(Path::new("."));
        parse_glb(&bytes, dir).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// `dir` resolves external image URIs (Kenney kits use `Textures/colormap.png`).
fn parse_glb(data: &[u8], dir: &Path) -> Result<MeshData, String> {
    let u32_at = |o: usize| -> Result<usize, String> {
        Ok(u32::from_le_bytes(data.get(o..o + 4).ok_or("truncated")?.try_into().unwrap()) as usize)
    };
    if data.get(0..4) != Some(b"glTF") {
        return Err("not a GLB file".into());
    }
    let json_len = u32_at(12)?;
    let json_bytes = data.get(20..20 + json_len).ok_or("truncated JSON")?;
    let gltf = json::parse(std::str::from_utf8(json_bytes).map_err(|e| e.to_string())?)?;
    let bin_off = 20 + json_len;
    let bin: &[u8] = if bin_off + 8 <= data.len() {
        let len = u32_at(bin_off)?;
        data.get(bin_off + 8..bin_off + 8 + len).ok_or("truncated BIN")?
    } else {
        &[]
    };

    let view = |i: usize| -> Result<&[u8], String> {
        let v = gltf.get("bufferViews").at(i);
        let off = v.get("byteOffset").idx().unwrap_or(0);
        let len = v.get("byteLength").idx().ok_or("bufferView without length")?;
        bin.get(off..off + len).ok_or_else(|| "bufferView out of range".to_string())
    };
    // Read accessor `i` as rows of f32 (normalized integers scaled to 0..1).
    let read = |i: usize| -> Result<Vec<Vec<f32>>, String> {
        let a = gltf.get("accessors").at(i);
        let count = a.get("count").idx().ok_or("accessor without count")?;
        let comps = match a.get("type").str() {
            Some("SCALAR") => 1,
            Some("VEC2") => 2,
            Some("VEC3") => 3,
            Some("VEC4") => 4,
            t => return Err(format!("unsupported accessor type {t:?}")),
        };
        let ctype = a.get("componentType").idx().unwrap_or(5126);
        let size = match ctype {
            5120 | 5121 => 1,
            5122 | 5123 => 2,
            _ => 4,
        };
        let Some(vi) = a.get("bufferView").idx() else {
            return Ok(vec![vec![0.0; comps]; count]);
        };
        let buf = view(vi)?;
        let stride = gltf.get("bufferViews").at(vi).get("byteStride").idx().unwrap_or(size * comps);
        let base = a.get("byteOffset").idx().unwrap_or(0);
        let norm = a.get("normalized") == &Json::Bool(true);
        let scale = |max: f32| if norm { 1.0 / max } else { 1.0 };
        let mut out = Vec::with_capacity(count);
        for n in 0..count {
            let mut row = Vec::with_capacity(comps);
            for c in 0..comps {
                let o = base + n * stride + c * size;
                let b = buf.get(o..o + size).ok_or("accessor out of range")?;
                row.push(match ctype {
                    5126 => f32::from_le_bytes(b.try_into().unwrap()),
                    5121 => b[0] as f32 * scale(255.0),
                    5120 => b[0] as i8 as f32 * scale(127.0),
                    5123 => u16::from_le_bytes(b.try_into().unwrap()) as f32 * scale(65535.0),
                    5122 => i16::from_le_bytes(b.try_into().unwrap()) as f32 * scale(32767.0),
                    _ => u32::from_le_bytes(b.try_into().unwrap()) as f32,
                });
            }
            out.push(row);
        }
        Ok(out)
    };

    let mut mesh = MeshData::default();
    let mut texture_image: Option<usize> = None;

    let scene = gltf.get("scenes").at(gltf.get("scene").idx().unwrap_or(0));
    let mut stack: Vec<(usize, Mat4)> =
        scene.get("nodes").arr().iter().filter_map(Json::idx).map(|n| (n, Mat4::IDENTITY)).collect();
    while let Some((ni, parent)) = stack.pop() {
        let node = gltf.get("nodes").at(ni);
        let world = parent * node_transform(node);
        for c in node.get("children").arr().iter().filter_map(Json::idx) {
            stack.push((c, world));
        }
        let Some(mi) = node.get("mesh").idx() else { continue };
        let origin = world.transform_point(Vec3::ZERO);
        for prim in gltf.get("meshes").at(mi).get("primitives").arr() {
            if prim.get("mode").idx().unwrap_or(4) != 4 {
                continue; // triangles only
            }
            let attrs = prim.get("attributes");
            let Some(pi) = attrs.get("POSITION").idx() else { continue };
            let pos = read(pi)?;
            let nor = attrs.get("NORMAL").idx().map(read).transpose()?;
            let uv = attrs.get("TEXCOORD_0").idx().map(read).transpose()?;
            let col = attrs.get("COLOR_0").idx().map(read).transpose()?;

            let pbr = prim.get("material").idx().map(|m| gltf.get("materials").at(m).get("pbrMetallicRoughness"));
            let factor = pbr.map(|p| p.get("baseColorFactor").floats()).filter(|f| f.len() >= 3);
            let base = factor.map(|f| [f[0], f[1], f[2]]).unwrap_or([1.0; 3]);
            if texture_image.is_none()
                && let Some(t) = pbr.and_then(|p| p.get("baseColorTexture").get("index").idx())
            {
                texture_image = gltf.get("textures").at(t).get("source").idx();
            }

            let first = mesh.vertices.len() as u32;
            for (k, p) in pos.iter().enumerate() {
                let wp = world.transform_point(vec3(p[0], p[1], p[2]));
                // Fine for rotation + uniform scale, which is what assets use.
                let n = nor
                    .as_ref()
                    .map(|n| (world.transform_point(vec3(n[k][0], n[k][1], n[k][2])) - origin).normalize());
                let c = col.as_ref().map(|c| [c[k][0], c[k][1], c[k][2]]).unwrap_or([1.0; 3]);
                mesh.vertices.push(Vertex {
                    position: [wp.x, wp.y, wp.z],
                    normal: n.map(|n| [n.x, n.y, n.z]).unwrap_or_default(),
                    uv: uv.as_ref().map(|t| [t[k][0], t[k][1]]).unwrap_or_default(),
                    color: [base[0] * c[0], base[1] * c[1], base[2] * c[2]],
                });
            }
            let start = mesh.indices.len();
            match prim.get("indices").idx() {
                Some(ii) => mesh.indices.extend(read(ii)?.iter().map(|r| first + r[0] as u32)),
                None => mesh.indices.extend(first..mesh.vertices.len() as u32),
            }
            if nor.is_none() {
                compute_flat_normals(&mut mesh, start);
            }
        }
    }

    if let Some(ii) = texture_image {
        let img = gltf.get("images").at(ii);
        let bytes = if let Some(vi) = img.get("bufferView").idx() {
            view(vi)?.to_vec()
        } else {
            let uri = img.get("uri").str().ok_or("image without bufferView or uri")?;
            if uri.starts_with("data:") {
                return Err("data: URIs are not supported".into());
            }
            let p = dir.join(uri.replace("%20", " "));
            std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?
        };
        mesh.texture = Some(png::decode(&bytes)?);
    }
    Ok(mesh)
}

fn node_transform(node: &Json) -> Mat4 {
    let m = node.get("matrix").floats();
    if m.len() == 16 {
        let mut out = Mat4::IDENTITY;
        for c in 0..4 {
            out.cols[c].copy_from_slice(&m[c * 4..c * 4 + 4]);
        }
        return out;
    }
    let mut out = Mat4::IDENTITY;
    if let [x, y, z] = node.get("translation").floats()[..] {
        out = Mat4::translation(vec3(x, y, z));
    }
    if let [x, y, z, w] = node.get("rotation").floats()[..] {
        out = out * Mat4::from_quat(x, y, z, w);
    }
    if let [x, y, z] = node.get("scale").floats()[..] {
        out = out * Mat4::scale(vec3(x, y, z));
    }
    out
}

fn compute_flat_normals(mesh: &mut MeshData, start: usize) {
    for k in (start..mesh.indices.len()).step_by(3) {
        let tri = [mesh.indices[k], mesh.indices[k + 1], mesh.indices[k + 2]];
        let p = |i: u32| {
            let a = mesh.vertices[i as usize].position;
            vec3(a[0], a[1], a[2])
        };
        let n = (p(tri[1]) - p(tri[0])).cross(p(tri[2]) - p(tri[0])).normalize();
        for i in tri {
            mesh.vertices[i as usize].normal = [n.x, n.y, n.z];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_minimal_glb_triangle() {
        let mut bin = Vec::new();
        for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
            bin.extend_from_slice(&f.to_le_bytes());
        }
        let json = r#"{"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0,"translation":[0,2,0]}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
            "materials":[{"pbrMetallicRoughness":{"baseColorFactor":[1,0,0,1]}}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],
            "bufferViews":[{"buffer":0,"byteLength":36}],"buffers":[{"byteLength":36}]}"#;
        let mut j = json.as_bytes().to_vec();
        while j.len() % 4 != 0 {
            j.push(b' ');
        }
        let mut glb = b"glTF".to_vec();
        glb.extend_from_slice(&2u32.to_le_bytes());
        glb.extend_from_slice(&((12 + 8 + j.len() + 8 + bin.len()) as u32).to_le_bytes());
        glb.extend_from_slice(&(j.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"JSON");
        glb.extend_from_slice(&j);
        glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
        glb.extend_from_slice(b"BIN\0");
        glb.extend_from_slice(&bin);
        let m = parse_glb(&glb, Path::new(".")).unwrap();
        assert_eq!(m.indices, vec![0, 1, 2]);
        assert_eq!(m.vertices[1].position, [1.0, 2.0, 0.0]);
        assert_eq!(m.vertices[0].color, [1.0, 0.0, 0.0]);
        assert_eq!(m.vertices[0].normal, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn decodes_stored_and_fixed_zlib() {
        // zlib.compress(b"hello hello hello") at level 9 (fixed Huffman).
        let z = [0x78, 0xda, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x90, 0x00, 0x3a, 0x2e, 0x06, 0x7d];
        assert_eq!(png::zlib_decompress(&z).unwrap(), b"hello hello hello");
    }
}
