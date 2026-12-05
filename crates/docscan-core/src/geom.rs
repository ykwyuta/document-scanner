//! 幾何計算: 点・直線・四角形・射影変換 (ホモグラフィ)。

use std::ops::{Add, Mul, Sub};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
    pub fn dot(self, o: Point) -> f64 {
        self.x * o.x + self.y * o.y
    }
    pub fn cross(self, o: Point) -> f64 {
        self.x * o.y - self.y * o.x
    }
    pub fn len(self) -> f64 {
        self.x.hypot(self.y)
    }
    pub fn dist(self, o: Point) -> f64 {
        (self - o).len()
    }
    pub fn lerp(self, o: Point, t: f64) -> Point {
        self + (o - self) * t
    }
    pub fn normalized(self) -> Point {
        let l = self.len();
        if l > 0.0 { self * (1.0 / l) } else { self }
    }
}

impl Add for Point {
    type Output = Point;
    fn add(self, o: Point) -> Point {
        Point::new(self.x + o.x, self.y + o.y)
    }
}
impl Sub for Point {
    type Output = Point;
    fn sub(self, o: Point) -> Point {
        Point::new(self.x - o.x, self.y - o.y)
    }
}
impl Mul<f64> for Point {
    type Output = Point;
    fn mul(self, k: f64) -> Point {
        Point::new(self.x * k, self.y * k)
    }
}

/// 直線 `n · p = c` (n は単位法線)。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub n: Point,
    pub c: f64,
}

impl Line {
    pub fn through(a: Point, b: Point) -> Line {
        let d = (b - a).normalized();
        let n = Point::new(-d.y, d.x);
        Line { n, c: n.dot(a) }
    }
    /// Hough 表現 (x cosθ + y sinθ = ρ) から。
    pub fn from_polar(theta: f64, rho: f64) -> Line {
        Line { n: Point::new(theta.cos(), theta.sin()), c: rho }
    }
    pub fn signed_dist(&self, p: Point) -> f64 {
        self.n.dot(p) - self.c
    }
    /// 2 直線の交点 (ほぼ平行なら None)。
    pub fn intersect(&self, o: &Line) -> Option<Point> {
        let det = self.n.cross(o.n);
        if det.abs() < 1e-9 {
            return None;
        }
        Some(Point::new((self.c * o.n.y - o.c * self.n.y) / det, (self.n.x * o.c - o.n.x * self.c) / det))
    }
    /// 点群に全最小二乗で当てはめる (重み付き)。
    pub fn fit(points: &[(Point, f64)]) -> Option<Line> {
        let sw: f64 = points.iter().map(|p| p.1).sum();
        if points.len() < 2 || sw <= 0.0 {
            return None;
        }
        let mx = points.iter().map(|(p, w)| p.x * w).sum::<f64>() / sw;
        let my = points.iter().map(|(p, w)| p.y * w).sum::<f64>() / sw;
        let (mut sxx, mut sxy, mut syy) = (0.0, 0.0, 0.0);
        for (p, w) in points {
            let (dx, dy) = (p.x - mx, p.y - my);
            sxx += w * dx * dx;
            sxy += w * dx * dy;
            syy += w * dy * dy;
        }
        // 共分散行列の最大固有ベクトル = 直線の方向
        let theta = 0.5 * (2.0 * sxy).atan2(sxx - syy);
        let d = Point::new(theta.cos(), theta.sin());
        let n = Point::new(-d.y, d.x);
        Some(Line { n, c: n.dot(Point::new(mx, my)) })
    }
}

/// 書類の四隅。順序は 左上・右上・右下・左下 (画像座標で時計回り)。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quad(pub [Point; 4]);

impl Quad {
    pub fn from_rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Quad {
        Quad([Point::new(x0, y0), Point::new(x1, y0), Point::new(x1, y1), Point::new(x0, y1)])
    }

    /// 画像の端から `inset` (割合) 内側の長方形。検出できなかったときの初期値。
    pub fn default_for(w: u32, h: u32, inset: f64) -> Quad {
        let (w, h) = (w as f64, h as f64);
        Quad::from_rect(w * inset, h * inset, w * (1.0 - inset), h * (1.0 - inset))
    }

    /// 任意の順の 4 点を「左上から時計回り」に並べ替える。
    pub fn ordered(pts: [Point; 4]) -> Quad {
        let c = pts.iter().fold(Point::default(), |a, &p| a + p) * 0.25;
        let mut v = pts;
        // 画像座標 (y 下向き) で atan2 が増える向き = 時計回り
        v.sort_by(|a, b| (a.y - c.y).atan2(a.x - c.x).total_cmp(&(b.y - c.y).atan2(b.x - c.x)));
        let start = (0..4).min_by(|&i, &j| (v[i].x + v[i].y).total_cmp(&(v[j].x + v[j].y))).unwrap();
        Quad([v[start], v[(start + 1) % 4], v[(start + 2) % 4], v[(start + 3) % 4]])
    }

    pub fn scale(&self, k: f64) -> Quad {
        Quad(self.0.map(|p| p * k))
    }

    pub fn centroid(&self) -> Point {
        self.0.iter().fold(Point::default(), |a, &p| a + p) * 0.25
    }

    /// 符号付き面積 (時計回り = 正)。
    pub fn signed_area(&self) -> f64 {
        let p = &self.0;
        0.5 * (0..4).map(|i| p[i].cross(p[(i + 1) % 4])).sum::<f64>()
    }

    pub fn area(&self) -> f64 {
        self.signed_area().abs()
    }

    /// 凸で、時計回りに並んでいるか。
    pub fn is_convex(&self) -> bool {
        let p = &self.0;
        (0..4).all(|i| {
            let a = p[(i + 1) % 4] - p[i];
            let b = p[(i + 2) % 4] - p[(i + 1) % 4];
            a.cross(b) > 1e-6
        })
    }

    pub fn side(&self, i: usize) -> (Point, Point) {
        (self.0[i], self.0[(i + 1) % 4])
    }

    pub fn perimeter(&self) -> f64 {
        (0..4).map(|i| self.0[i].dist(self.0[(i + 1) % 4])).sum()
    }

    /// 対応する角どうしの最大距離。
    pub fn max_corner_dist(&self, o: &Quad) -> f64 {
        (0..4).map(|i| self.0[i].dist(o.0[i])).fold(0.0, f64::max)
    }

    /// 点を画像内 `[0,w]×[0,h]` に収める。
    pub fn clamped(&self, w: f64, h: f64) -> Quad {
        Quad(self.0.map(|p| Point::new(p.x.clamp(0.0, w), p.y.clamp(0.0, h))))
    }

    /// 90° 単位で回転した画像 (時計回りに `quarter` 回) 上の座標に変換する。
    pub fn rotated(&self, quarter: u8, w: f64, h: f64) -> Quad {
        let pts = self.0.map(|p| match quarter % 4 {
            1 => Point::new(h - p.y, p.x),
            2 => Point::new(w - p.x, h - p.y),
            3 => Point::new(p.y, w - p.x),
            _ => p,
        });
        Quad::ordered(pts)
    }
}

/// 3×3 射影変換行列 (行優先, h[8] = 1)。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Homography(pub [f64; 9]);

impl Homography {
    /// `src[i]` を `dst[i]` に写す射影変換を求める。
    pub fn from_points(src: &[Point; 4], dst: &[Point; 4]) -> Option<Homography> {
        let mut a = [[0.0f64; 9]; 8];
        for i in 0..4 {
            let (x, y) = (src[i].x, src[i].y);
            let (u, v) = (dst[i].x, dst[i].y);
            a[2 * i] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y, u];
            a[2 * i + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y, v];
        }
        let h = solve8(a)?;
        Some(Homography([h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7], 1.0]))
    }

    pub fn apply(&self, p: Point) -> Point {
        let h = &self.0;
        let w = h[6] * p.x + h[7] * p.y + h[8];
        Point::new((h[0] * p.x + h[1] * p.y + h[2]) / w, (h[3] * p.x + h[4] * p.y + h[5]) / w)
    }
}

/// 8 元連立一次方程式 (拡大係数行列) を部分ピボット付きガウス消去で解く。
fn solve8(mut a: [[f64; 9]; 8]) -> Option<[f64; 8]> {
    for col in 0..8 {
        let piv = (col..8).max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))?;
        if a[piv][col].abs() < 1e-12 {
            return None;
        }
        a.swap(col, piv);
        let pivot = a[col];
        for (r, row) in a.iter_mut().enumerate() {
            if r != col {
                let f = row[col] / pivot[col];
                if f != 0.0 {
                    for (v, p) in row[col..].iter_mut().zip(&pivot[col..]) {
                        *v -= f * p;
                    }
                }
            }
        }
    }
    let mut x = [0.0; 8];
    for i in 0..8 {
        x[i] = a[i][8] / a[i][i];
    }
    Some(x)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn homography_maps_corners() {
        let src = Quad::from_rect(0.0, 0.0, 100.0, 50.0).0;
        let dst = [Point::new(10.0, 20.0), Point::new(200.0, 5.0), Point::new(220.0, 180.0), Point::new(0.0, 150.0)];
        let h = Homography::from_points(&src, &dst).unwrap();
        for i in 0..4 {
            assert!(h.apply(src[i]).dist(dst[i]) < 1e-6);
        }
    }

    #[test]
    fn ordering_and_convexity() {
        let q = Quad::ordered([
            Point::new(90.0, 95.0),
            Point::new(10.0, 12.0),
            Point::new(5.0, 80.0),
            Point::new(100.0, 8.0),
        ]);
        assert_eq!(q.0[0], Point::new(10.0, 12.0));
        assert_eq!(q.0[1], Point::new(100.0, 8.0));
        assert_eq!(q.0[2], Point::new(90.0, 95.0));
        assert_eq!(q.0[3], Point::new(5.0, 80.0));
        assert!(q.is_convex());
        assert!(q.signed_area() > 0.0);
    }

    #[test]
    fn line_intersection_and_fit() {
        let a = Line::through(Point::new(0.0, 0.0), Point::new(10.0, 10.0));
        let b = Line::through(Point::new(0.0, 10.0), Point::new(10.0, 0.0));
        assert!(a.intersect(&b).unwrap().dist(Point::new(5.0, 5.0)) < 1e-9);
        let pts: Vec<_> = (0..20).map(|i| (Point::new(i as f64, 3.0 + 0.5 * i as f64), 1.0)).collect();
        let l = Line::fit(&pts).unwrap();
        assert!(l.signed_dist(Point::new(4.0, 5.0)).abs() < 1e-9);
    }
}
