use super::{Channel::*, Op};

type Matrix = [[f32; 4]; 3];
const ID: Matrix = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];
fn lerp(dst: Matrix, amount: f32) -> Matrix {
    std::array::from_fn(|r| std::array::from_fn(|c| ID[r][c] + (dst[r][c] - ID[r][c]) * amount))
}
fn levels(slope: f32, bias: f32) -> Matrix {
    [
        [slope, 0., 0., bias],
        [0., slope, 0., bias],
        [0., 0., slope, bias],
    ]
}
fn transform(op: Op) -> Matrix {
    let n = op.value();
    match op.0 {
        Brightness => levels(n, 0.),
        Contrast => levels(n, 127.5 * (1. - n)),
        Invert => levels(1. - 2. * n, 255. * n),
        Grayscale => lerp([[0.2126, 0.7152, 0.0722, 0.]; 3], n),
        Saturation => lerp([[0.213, 0.715, 0.072, 0.]; 3], 1. - n),
        Sepia => lerp(
            [
                [0.393, 0.769, 0.189, 0.],
                [0.349, 0.686, 0.168, 0.],
                [0.272, 0.534, 0.131, 0.],
            ],
            n,
        ),
        Hue => {
            let (s, c) = n.to_radians().sin_cos();
            let a = lerp([[0.213, 0.715, 0.072, 0.]; 3], 1. - c);
            let b = [
                [-0.213, -0.715, 0.928, 0.],
                [0.143, 0.140, -0.283, 0.],
                [-0.787, 0.715, 0.072, 0.],
            ];
            std::array::from_fn(|r| std::array::from_fn(|col| a[r][col] + s * b[r][col]))
        }
        Opacity | Blur => ID,
    }
}

fn compose(m: Matrix, n: Matrix) -> Matrix {
    std::array::from_fn(|r| {
        std::array::from_fn(|c| {
            m[r][0] * n[0][c]
                + m[r][1] * n[1][c]
                + m[r][2] * n[2][c]
                + if c == 3 { m[r][3] } else { 0. }
        })
    })
}

// Channel-independent filters need a single 256-byte lookup table. A color
// matrix uses 3 x 256 precomputed contributions with fixed-point rounding.
// Tables are built only for active images and videos and shared by outputs.
#[derive(Debug)]
enum Map {
    Scalar([u8; 256]),
    Color(Box<[[[i32; 3]; 256]; 3]>),
}
#[derive(Debug)]
pub(super) struct Tables {
    map: Map,
    alpha: Option<[u8; 256]>,
}
impl Tables {
    pub(super) fn compile(ops: &[Op]) -> Self {
        let opacity = ops
            .iter()
            .filter(|op| op.0 == Opacity)
            .map(|op| op.value())
            .product::<f32>();
        let alpha =
            (opacity != 1.).then(|| std::array::from_fn(|i| (i as f32 * opacity).round() as u8));
        let map = if ops
            .iter()
            .all(|op| matches!(op.0, Brightness | Contrast | Invert | Opacity | Blur))
        {
            let steps: Vec<_> = ops.iter().copied().map(transform).collect();
            Map::Scalar(std::array::from_fn(|i| {
                steps
                    .iter()
                    .fold(i as f32, |v, m| (m[0][0] * v + m[0][3]).clamp(0., 255.))
                    .round() as u8
            }))
        } else {
            let m = ops.iter().fold(ID, |m, op| compose(transform(*op), m));
            let terms = std::array::from_fn(|input| {
                std::array::from_fn(|v| {
                    std::array::from_fn(|output| {
                        let a = m[2 - output];
                        let term = a[2 - input] * v as f32 + if input == 0 { a[3] } else { 0. };
                        (term * 4096.).round().clamp(-500_000_000., 500_000_000.) as i32
                    })
                })
            });
            Map::Color(Box::new(terms))
        };
        Self { map, alpha }
    }
    pub(super) fn apply(&self, bgra: &mut [u8]) {
        match &self.map {
            Map::Scalar(t) => {
                for pixel in bgra.chunks_exact_mut(4) {
                    pixel[0] = t[pixel[0] as usize];
                    pixel[1] = t[pixel[1] as usize];
                    pixel[2] = t[pixel[2] as usize];
                }
            }
            Map::Color(t) => {
                for pixel in bgra.chunks_exact_mut(4) {
                    let b = t[0][pixel[0] as usize];
                    let g = t[1][pixel[1] as usize];
                    let r = t[2][pixel[2] as usize];
                    for i in 0..3 {
                        pixel[i] = ((b[i] + g[i] + r[i] + 2048) >> 12).clamp(0, 255) as u8;
                    }
                }
            }
        }
        if let Some(alpha) = &self.alpha {
            for pixel in bgra.chunks_exact_mut(4) {
                pixel[3] = alpha[pixel[3] as usize]
            }
        }
    }
}
