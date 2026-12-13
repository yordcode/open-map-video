//! Estimate downstream flow inside connected water. Distances travel through
//! wet cells, so nearby banks of a meander cannot short-circuit a bend.
use glam::Vec2;
use std::{cmp::Ordering, collections::BinaryHeap};
const SIDE: usize = 128;
#[derive(Clone, Copy, PartialEq)]
struct Step(f32, usize);
impl Eq for Step {}
impl Ord for Step {
    fn cmp(&self, b: &Self) -> Ordering {
        b.0.total_cmp(&self.0).then_with(|| b.1.cmp(&self.1))
    }
}
impl PartialOrd for Step {
    fn partial_cmp(&self, b: &Self) -> Option<Ordering> {
        Some(self.cmp(b))
    }
}
struct Channel {
    size: [usize; 2],
    unit: Vec2,
    wet: Vec<bool>,
    bank: Vec<f32>,
    cost: Vec<f32>,
    parent: Vec<usize>,
    owner: Vec<usize>,
}
impl Channel {
    fn point(&self, i: usize) -> Vec2 {
        Vec2::new((i % self.size[0]) as f32, (i / self.size[0]) as f32) * self.unit
    }
    fn adjacent(&self, i: usize) -> impl Iterator<Item = (usize, f32)> + '_ {
        let [w, h] = self.size;
        let x = (i % w) as i32;
        let y = (i / w) as i32;
        [
            (-1, 0),
            (1, 0),
            (0, -1),
            (0, 1),
            (-1, -1),
            (1, -1),
            (-1, 1),
            (1, 1),
        ]
        .into_iter()
        .filter_map(move |(dx, dy)| {
            let (a, b) = (x + dx, y + dy);
            if a < 0 || b < 0 || a >= w as i32 || b >= h as i32 {
                return None;
            }
            let j = b as usize * w + a as usize;
            if !self.wet[j]
                || (dx != 0
                    && dy != 0
                    && !self.wet[y as usize * w + a as usize]
                    && !self.wet[b as usize * w + x as usize])
            {
                return None;
            }
            Some((j, (Vec2::new(dx as f32, dy as f32) * self.unit).length()))
        })
    }
    fn walk(&mut self, seeds: &[usize], centered: bool) -> (usize, Vec<usize>) {
        let mut queue = BinaryHeap::new();
        for &i in seeds {
            self.cost[i] = 0.;
            self.owner[i] = i;
            self.parent[i] = i;
            queue.push(Step(0., i));
        }
        let mut visited = Vec::new();
        let mut last = seeds[0];
        while let Some(Step(cost, i)) = queue.pop() {
            if cost > self.cost[i] {
                continue;
            }
            last = i;
            visited.push(i);
            let mut next = [(0, 0.); 8];
            let mut len = 0;
            for edge in self.adjacent(i) {
                next[len] = edge;
                len += 1;
            }
            for &(j, length) in &next[..len] {
                let penalty = if centered {
                    1. + 3. * self.unit.min_element() / (self.unit.min_element() + self.bank[j])
                } else {
                    1.
                };
                let candidate = cost + length * penalty;
                if candidate < self.cost[j] {
                    self.cost[j] = candidate;
                    self.parent[j] = i;
                    self.owner[j] = self.owner[i];
                    queue.push(Step(candidate, j));
                }
            }
        }
        (last, visited)
    }
    fn reset(&mut self, cells: &[usize]) {
        for &i in cells {
            self.cost[i] = f32::INFINITY;
        }
    }
}
pub struct Flow {
    pub size: [usize; 2],
    pub scale: [f32; 2],
    pub pixels: Vec<u8>,
    pub heading: Vec<u8>,
}
impl Flow {
    pub fn estimate(
        size: [usize; 2],
        physical: [f32; 2],
        wet: &[bool],
        outlet_bearing: Option<f32>,
    ) -> Self {
        let [w, h] = size.map(|s| (s * SIDE / size[0].max(size[1])).clamp(1, s));
        let unit = Vec2::new(physical[0] / w as f32, physical[1] / h as f32);
        let mut cells = vec![false; w * h];
        for (i, &value) in wet.iter().enumerate() {
            if value {
                let x = (i % size[0]) * w / size[0];
                let y = (i / size[0]) * h / size[1];
                cells[y * w + x] = true;
            }
        }
        let bank = super::ocean::distance_field([w, h], unit.to_array(), cells.iter().map(|b| !*b));
        let mut c = Channel {
            size: [w, h],
            unit,
            wet: cells,
            bank,
            cost: vec![f32::INFINITY; w * h],
            parent: vec![0; w * h],
            owner: vec![0; w * h],
        };
        let mut seen = vec![false; w * h];
        let mut ordinal = vec![0usize; w * h];
        let mut coords = vec![Vec2::ZERO; w * h];
        let mut heading = vec![0; w * h];
        let outlet_direction = outlet_bearing.map(|bearing| {
            let (east, north) = bearing.to_radians().sin_cos();
            Vec2::new(east, -north)
        });
        for seed in 0..w * h {
            if seen[seed] || !c.wet[seed] {
                continue;
            }
            let (a, component) = c.walk(&[seed], false);
            c.reset(&component);
            for &i in &component {
                seen[i] = true;
            }
            let (b, _) = c.walk(&[a], false);
            c.reset(&component);
            c.walk(&[a], true);
            let mut path = vec![b];
            let mut j = b;
            while j != a {
                j = c.parent[j];
                path.push(j);
            }
            if c.point(*path.last().unwrap()).x < c.point(path[0]).x {
                path.reverse();
            }
            let vector = c.point(*path.last().unwrap()) - c.point(path[0]);
            let angle = vector.x.atan2(-vector.y).rem_euclid(std::f32::consts::TAU);
            let heading_byte = (angle / std::f32::consts::TAU * 255.).round() as u8;
            for &i in &component {
                heading[i] = heading_byte;
            }
            // Average the grid staircase before projecting nearby cells onto the
            // channel. Restrict each projection to the reachable bank of a bend.
            let line: Vec<_> = (0..path.len())
                .map(|k| {
                    let radius = 3.min(k).min(path.len() - 1 - k);
                    let points = &path[k - radius..=k + radius];
                    points.iter().map(|&i| c.point(i)).sum::<Vec2>() / points.len() as f32
                })
                .collect();
            let mut along = vec![0.; path.len()];
            for (k, &i) in path.iter().enumerate() {
                ordinal[i] = k;
                if k > 0 {
                    along[k] = along[k - 1] + line[k].distance(line[k - 1]);
                }
            }
            c.reset(&component);
            c.walk(&path, false);
            for &i in &component {
                let k = ordinal[c.owner[i]];
                let p = c.point(i);
                let mut best = f32::INFINITY;
                for j in k.saturating_sub(12)..(k + 12).min(line.len() - 1) {
                    let delta = line[j + 1] - line[j];
                    let l = delta.length_squared();
                    if l <= 1e-12 {
                        continue;
                    }
                    let t = ((p - line[j]).dot(delta) / l).clamp(0., 1.);
                    let offset = p - line[j] - delta * t;
                    let d = offset.length_squared();
                    if d < best {
                        best = d;
                        coords[i] = Vec2::new(
                            along[j] + t * l.sqrt(),
                            d.sqrt() * delta.perp_dot(offset).signum(),
                        );
                    }
                }
            }
            if let Some(direction) = outlet_direction {
                let outlet = component
                    .iter()
                    .copied()
                    .max_by(|&a, &b| {
                        c.point(a)
                            .dot(direction)
                            .total_cmp(&c.point(b).dot(direction))
                            .then_with(|| c.bank[a].total_cmp(&c.bank[b]))
                    })
                    .unwrap_or(seed);
                c.reset(&component);
                let (farthest, _) = c.walk(&[outlet], false);
                for &i in &component {
                    coords[i].x = c.cost[farthest] - c.cost[i];
                }
            }
        }
        // Extend one bank cell so filtering doesn't pull the encoded phase toward zero.
        for i in 0..w * h {
            if !c.wet[i]
                && let Some((j, _)) = c.adjacent(i).next()
            {
                coords[i] = coords[j];
                heading[i] = heading[j];
            }
        }
        let scale = coords.iter().fold(Vec2::ONE, |s, c| s.max(c.abs()));
        let mut pixels = Vec::with_capacity(w * h * 4);
        for coord in coords {
            let along = ((coord.x / scale.x).clamp(0., 1.) * 65535.).round() as u16;
            let side = ((coord.y / scale.y * 0.5 + 0.5).clamp(0., 1.) * 65535.).round() as u16;
            pixels.extend_from_slice(&along.to_be_bytes());
            pixels.extend_from_slice(&side.to_be_bytes());
        }
        Self {
            size: [w, h],
            scale: scale.to_array(),
            heading,
            pixels,
        }
    }
    #[cfg(test)]
    pub fn coordinates(&self, x: usize, y: usize) -> [f32; 2] {
        let i = (y * self.size[0] + x) * 4;
        let p = &self.pixels[i..i + 4];
        [
            u16::from_be_bytes([p[0], p[1]]) as f32 / 65535. * self.scale[0],
            (u16::from_be_bytes([p[2], p[3]]) as f32 / 65535. * 2. - 1.) * self.scale[1],
        ]
    }
}
