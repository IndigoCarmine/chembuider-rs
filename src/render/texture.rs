//! The textures hand-drawn bond looks are drawn through: tiles of paper grain, chalk tooth,
//! crayon wax, watercolour bloom and bristle streaks, and a chalk speck stamped on its own.
//! Each is an alpha map (white, its alpha the texture), made here from integer noise, so every
//! backend draws the same texture on every platform:
//!
//! | | how a textured polygon is drawn |
//! |---|---|
//! | SVG | filled in its colour through a luminance mask of the texture's image (a PNG) |
//! | canvas | a mesh with the texture (repeating), its vertices' colour the polygon's |
//! | EMF | rasterized from the SVG with the other textured polygons, one bitmap |
//!
//! Where a texture lies on a polygon is a [`UvMap`]: page pixels to texture tiles, so a grain
//! keeps its place on the page across the bonds and moves with the drawing.

use egui::{Pos2, Vec2};
use std::sync::OnceLock;

/// A texture's side, in texels.
pub const SIZE: usize = 128;

/// A texture a hand-drawn look is drawn through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Texture {
    /// Fine paper grain, as graphite catches on it: mostly solid, finely speckled.
    Paper,
    /// Coarse tooth, as chalk or a coloured pencil skips over it: broken, high contrast.
    Tooth,
    /// Crayon wax: streaks along the stroke (the texture's x), broken across.
    Wax,
    /// Watercolour bloom: soft blotches of more and less pigment.
    Bloom,
    /// Bristle streaks along the stroke (the texture's x), as a brush loaded with paint leaves.
    Bristle,
    /// One speck of chalk dust: stamped once, not tiled.
    Speck,
}

impl Texture {
    pub const ALL: [Texture; 6] =
        [Texture::Paper, Texture::Tooth, Texture::Wax, Texture::Bloom, Texture::Bristle, Texture::Speck];

    /// Whether the texture tiles the plane (all but a stamp).
    pub fn repeats(self) -> bool {
        self != Texture::Speck
    }

    /// A short name, for ids in an SVG and texture names on the canvas.
    pub fn name(self) -> &'static str {
        match self {
            Texture::Paper => "paper",
            Texture::Tooth => "tooth",
            Texture::Wax => "wax",
            Texture::Bloom => "bloom",
            Texture::Bristle => "bristle",
            Texture::Speck => "speck",
        }
    }

    /// The texture's alpha, [`SIZE`] × [`SIZE`], row by row from the top; made once.
    pub fn alpha(self) -> &'static [u8] {
        static MAPS: [OnceLock<Vec<u8>>; 6] = [const { OnceLock::new() }; 6];
        MAPS[self as usize].get_or_init(|| make(self))
    }

    /// The texture as a greyscale PNG (its alpha as grey: white is ink), for an SVG's luminance
    /// mask. Written uncompressed, without a codec.
    pub fn grey_png(self) -> Vec<u8> {
        grey_png(SIZE as u32, SIZE as u32, self.alpha())
    }

    /// [`grey_png`](Self::grey_png) as a `data:` URL.
    pub fn data_url(self) -> String {
        format!("data:image/png;base64,{}", base64(&self.grey_png()))
    }
}

/// Where a texture lies on a polygon ([`UvMap`]), and which texture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grain {
    pub texture: Texture,
    pub uv: UvMap,
}

/// Where a texture lies: a page point `p` is at texture coordinates
/// `((p - origin)·u, (p - origin)·v)`, in tiles (1 is one [`SIZE`]-texel tile).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UvMap {
    pub origin: Pos2,
    pub u: Vec2,
    pub v: Vec2,
}

impl UvMap {
    /// A grain `period` pixels a tile, its x along the unit direction `along`, anchored at
    /// `origin` (the drawing's own origin, so the grain moves with it).
    pub fn grain(origin: Pos2, along: Vec2, period: f32) -> Self {
        let across = Vec2::new(-along.y, along.x);
        UvMap { origin, u: along / period, v: across / period }
    }

    /// A stamp: the one tile over the square of side `2 * half` about `centre`, turned to
    /// `along`.
    pub fn stamp(centre: Pos2, along: Vec2, half: f32) -> Self {
        let across = Vec2::new(-along.y, along.x);
        let origin = centre - along * half - across * half;
        UvMap { origin, u: along / (2.0 * half), v: across / (2.0 * half) }
    }

    /// The texture coordinates of `p`, in tiles.
    pub fn at(&self, p: Pos2) -> [f32; 2] {
        let d = p - self.origin;
        [d.dot(self.u), d.dot(self.v)]
    }

    /// The SVG `patternTransform` of a pattern whose tile is [`SIZE`] user units square: the
    /// map from the tile's texels to the page, `matrix(a b c d e f)`.
    pub fn svg_matrix(&self) -> Option<[f32; 6]> {
        let det = self.u.x * self.v.y - self.u.y * self.v.x;
        if det.abs() < 1e-12 {
            return None;
        }
        let s = SIZE as f32;
        // The inverse of [[u.x, u.y], [v.x, v.y]], scaled from tiles to texels.
        let (a, c) = (self.v.y / det / s, -self.u.y / det / s);
        let (b, d) = (-self.v.x / det / s, self.u.x / det / s);
        Some([a, b, c, d, self.origin.x, self.origin.y])
    }
}

/// An 8-bit greyscale PNG of `grey` (`w` × `h`, row by row), its deflate stream stored
/// (uncompressed).
fn grey_png(w: u32, h: u32, grey: &[u8]) -> Vec<u8> {
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        !crc
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }
    // Each row after its filter byte (none).
    let mut raw = Vec::with_capacity(grey.len() + h as usize);
    for row in grey.chunks_exact(w as usize) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut zlib = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65_535).collect();
    for (k, block) in blocks.iter().enumerate() {
        zlib.push(u8::from(k + 1 == blocks.len()));
        let len = block.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    zlib.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&w.to_be_bytes());
    header.extend_from_slice(&h.to_be_bytes());
    header.extend_from_slice(&[8, 0, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &header);
    chunk(&mut out, b"IDAT", &zlib);
    chunk(&mut out, b"IEND", &[]);
    out
}

/// `bytes` in standard base64, padded.
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let n = group.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= group.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A pseudo-random value in `[0, 1)` for lattice point `(x, y)` of layer `seed` (SplitMix64).
fn lattice(seed: u64, x: u64, y: u64) -> f32 {
    let mut z = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (x << 32 | y).wrapping_add(0xD1B5_4A32_D192_ED03);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32
}

/// Tileable value noise at texel `(x, y)`: a lattice of `cx` × `cy` cells across the tile,
/// eased between its points, wrapping at the tile's edges.
fn value(seed: u64, cx: usize, cy: usize, x: usize, y: usize) -> f32 {
    let fx = x as f32 * cx as f32 / SIZE as f32;
    let fy = y as f32 * cy as f32 / SIZE as f32;
    let (ix, iy) = (fx as usize, fy as usize);
    let (tx, ty) = (fx - ix as f32, fy - iy as f32);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (sx, sy) = (ease(tx), ease(ty));
    let at = |i: usize, j: usize| lattice(seed, (i % cx) as u64, (j % cy) as u64);
    let top = at(ix, iy) + (at(ix + 1, iy) - at(ix, iy)) * sx;
    let bottom = at(ix, iy + 1) + (at(ix + 1, iy + 1) - at(ix, iy + 1)) * sx;
    top + (bottom - top) * sy
}

/// Octaves of [`value`] noise, each `(cx, cy, weight)`, normalized to `[0, 1]`.
fn fbm(seed: u64, octaves: &[(usize, usize, f32)], x: usize, y: usize) -> f32 {
    let total: f32 = octaves.iter().map(|o| o.2).sum();
    octaves.iter().enumerate().map(|(k, &(cx, cy, w))| w * value(seed + k as u64, cx, cy, x, y)).sum::<f32>() / total
}

fn smoothstep(lo: f32, hi: f32, v: f32) -> f32 {
    let t = ((v - lo) / (hi - lo)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The alpha of `texture`.
fn make(texture: Texture) -> Vec<u8> {
    let mut out = Vec::with_capacity(SIZE * SIZE);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fine = lattice(99, x as u64, y as u64);
            let a = match texture {
                Texture::Paper => {
                    let v = fbm(1, &[(8, 8, 0.5), (16, 16, 0.3), (64, 64, 0.2)], x, y);
                    0.45 + 0.55 * smoothstep(0.25, 0.6, v) - 0.25 * (fine - 0.5).max(0.0)
                }
                Texture::Tooth => {
                    let v = fbm(2, &[(16, 16, 0.5), (32, 32, 0.3), (64, 64, 0.2)], x, y);
                    smoothstep(0.4, 0.55, v) * (0.7 + 0.3 * fine)
                }
                Texture::Wax => {
                    let v = fbm(3, &[(4, 32, 0.6), (8, 64, 0.4)], x, y);
                    0.45 + 0.55 * smoothstep(0.3, 0.55, v)
                }
                Texture::Bloom => {
                    let v = fbm(4, &[(4, 4, 0.6), (8, 8, 0.3), (32, 32, 0.1)], x, y);
                    0.45 + 0.55 * smoothstep(0.2, 0.8, v)
                }
                Texture::Bristle => {
                    let v = fbm(5, &[(2, 48, 0.7), (4, 96, 0.3)], x, y);
                    0.55 + 0.45 * smoothstep(0.25, 0.75, v)
                }
                Texture::Speck => {
                    let c = (SIZE as f32 - 1.0) / 2.0;
                    let (dx, dy) = ((x as f32 - c) / c, (y as f32 - c) / c);
                    let r = (dx * dx + dy * dy).sqrt();
                    let edge = 0.75 + 0.25 * value(6, 8, 8, x, y);
                    (1.0 - smoothstep(edge - 0.2, edge, r)) * (0.6 + 0.4 * fine)
                }
            };
            out.push((a.clamp(0.0, 1.0) * 255.0).round() as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_texture_is_a_full_tile_with_both_ink_and_paper() {
        for t in Texture::ALL {
            let a = t.alpha();
            assert_eq!(a.len(), SIZE * SIZE, "{t:?}");
            let mean = a.iter().map(|&v| f32::from(v)).sum::<f32>() / a.len() as f32;
            assert!((40.0..235.0).contains(&mean), "{t:?} mean {mean}");
            assert!(a.iter().any(|&v| v > 200), "{t:?} has ink");
        }
        assert!(Texture::Tooth.alpha().iter().filter(|&&v| v < 30).count() > SIZE * SIZE / 10, "chalk skips");
        // A speck is clear at its corners: it is stamped, not tiled.
        let speck = Texture::Speck.alpha();
        assert_eq!(speck[0], 0);
        assert!(speck[SIZE * SIZE / 2 + SIZE / 2] > 100);
    }

    /// A tile's left edge continues its right, and its top its bottom, so it tiles seamlessly.
    #[test]
    fn tiles_wrap_without_a_seam() {
        for t in Texture::ALL.into_iter().filter(|t| t.repeats() && *t != Texture::Paper && *t != Texture::Tooth) {
            let a = t.alpha();
            let px = |x: usize, y: usize| f32::from(a[y * SIZE + x]);
            let jump = (0..SIZE).map(|y| (px(SIZE - 1, y) - px(0, y)).abs()).sum::<f32>() / SIZE as f32;
            let step = (0..SIZE).map(|y| (px(1, y) - px(0, y)).abs()).sum::<f32>() / SIZE as f32;
            assert!(jump < step * 3.0 + 6.0, "{t:?}: across the seam {jump}, inside {step}");
        }
    }

    #[test]
    fn wax_and_bristles_streak_along_x() {
        for t in [Texture::Wax, Texture::Bristle] {
            let a = t.alpha();
            let px = |x: usize, y: usize| f32::from(a[y * SIZE + x]);
            let along: f32 = (0..SIZE - 1).map(|x| (px(x + 1, 40) - px(x, 40)).abs()).sum();
            let across: f32 = (0..SIZE - 1).map(|y| (px(40, y + 1) - px(40, y)).abs()).sum();
            assert!(across > 2.0 * along, "{t:?}: along {along} across {across}");
        }
    }

    #[test]
    fn a_uv_map_and_its_svg_matrix_are_inverse() {
        let map = UvMap::grain(Pos2::new(10.0, 20.0), Vec2::new(0.6, 0.8), 25.0);
        let m = map.svg_matrix().unwrap();
        for texel in [[0.0, 0.0], [128.0, 0.0], [17.0, 99.0]] {
            let p = Pos2::new(m[0] * texel[0] + m[2] * texel[1] + m[4], m[1] * texel[0] + m[3] * texel[1] + m[5]);
            let [u, v] = map.at(p);
            assert!((u * SIZE as f32 - texel[0]).abs() < 1e-3 && (v * SIZE as f32 - texel[1]).abs() < 1e-3);
        }
        // A stamp's square is exactly one tile.
        let stamp = UvMap::stamp(Pos2::new(5.0, 5.0), Vec2::new(1.0, 0.0), 2.0);
        assert_eq!(stamp.at(Pos2::new(3.0, 3.0)), [0.0, 0.0]);
        assert_eq!(stamp.at(Pos2::new(7.0, 7.0)), [1.0, 1.0]);
    }

    #[test]
    fn a_texture_is_a_png_of_its_alpha() {
        let png = Texture::Bloom.grey_png();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        // Uncompressed: every row's texels are there as they are.
        let row = &Texture::Bloom.alpha()[5 * SIZE..6 * SIZE];
        assert!(png.windows(SIZE).any(|w| w == row));
        assert!(Texture::Speck.data_url().starts_with("data:image/png;base64,iVBORw0KGgo"));
    }

    #[test]
    fn base64_is_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }
}
