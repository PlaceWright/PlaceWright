//! Breaking a solid into the parts of it nearest to each of some points
//! ([a Voronoi diagram](https://en.wikipedia.org/wiki/Voronoi_diagram)).

use super::{dot, sub, Join, Plane, Point, Solid};

/// The plane halfway between two points, facing the second.
fn between(one: Point, two: Point) -> Option<Plane> {
    let way = sub(two, one);
    let long = dot(way, way).sqrt();
    if !long.is_normal() {
        return None;
    }
    let normal = way.map(|n| n / long);
    let half = [0, 1, 2].map(|axis| (one[axis] + two[axis]) / 2.0);
    Some(Plane {
        normal,
        off: dot(normal, half),
    })
}

impl Solid {
    /// The parts of the solid nearest to the points of each group, in the groups' order;
    /// one no part is nearest to is empty. `None` if there would be too many faces.
    pub fn broken(&self, groups: &[Vec<[f64; 3]>]) -> Option<Vec<Solid>> {
        let by = Solid::even([self]);
        let sites = groups
            .iter()
            .map(|sites| sites.iter().map(|at| at.map(|n| n * by)));
        let sites: Vec<Vec<Point>> = sites.map(Iterator::collect).collect();
        let parts = self.sized(by).broken_even(&sites)?.into_iter();
        Some(parts.map(|part| part.merged().sized(1.0 / by)).collect())
    }

    fn broken_even(&self, groups: &[Vec<Point>]) -> Option<Vec<Solid>> {
        let sites: Vec<(usize, Point)> = groups
            .iter()
            .enumerate()
            .flat_map(|(group, sites)| sites.iter().map(move |at| (group, *at)))
            .collect();
        // The cells of the group with most are found last, as what the others leave.
        let largest = (0..groups.len()).max_by_key(|group| groups[*group].len())?;
        let mut pieces: Vec<Vec<Solid>> = vec![Vec::new(); groups.len()];
        for (number, (group, at)) in sites.iter().enumerate() {
            if *group != largest || groups[largest].len() == 1 {
                let cell = self.cell(&sites, number, *at);
                pieces[*group].push(self.join(&cell, Join::Intersect)?);
            }
        }
        let mut parts = Vec::new();
        for cells in pieces {
            parts.push(Solid::all(cells, Join::Union)?);
        }
        if groups[largest].len() > 1 {
            let mut left = self.clone();
            for part in parts.iter().filter(|part| !part.is_empty()) {
                left = left.join(part, Join::Subtract)?;
            }
            parts[largest] = left;
        }
        Some(parts)
    }

    /// All that is nearer to one of the points than to any other, out to a little past
    /// the solid.
    fn cell(&self, sites: &[(usize, Point)], number: usize, at: Point) -> Solid {
        let (low, high) = self.bounds();
        let size = [0, 1, 2].map(|axis| ((high[axis] - low[axis]) * 1.5 + 1.0) as f32);
        let middle = [0, 1, 2].map(|axis| ((low[axis] + high[axis]) / 2.0) as f32);
        let level = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        let color = self.faces.first().map_or([255; 3], |face| face.color);
        let mut cell = Solid::block().colored(color).placed(size, level, middle);
        let away = |other: Point| {
            let way = sub(other, at);
            dot(way, way)
        };
        let mut others: Vec<(f64, Point)> = sites
            .iter()
            .enumerate()
            .filter(|(n, _)| *n != number)
            .map(|(_, (_, other))| (away(*other), *other))
            .collect();
        others.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (square, other) in others {
            let corners = cell.faces.iter().flat_map(|face| &face.corners);
            let reach = corners.map(|corner| away(*corner)).fold(0.0, f64::max);
            // No point as far as this, or further, has a say in what is left.
            if square > reach * 4.0 {
                break;
            }
            if let Some(plane) = between(at, other) {
                cell = cell.behind(&plane);
            }
        }
        cell
    }
}
