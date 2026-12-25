//! What the layout objects do: `UIListLayout`, `UIGridLayout`, `UITableLayout` and
//! `UIPageLayout`, and objects placed by their own `Position` where there is none.

use std::collections::HashMap;

use placewright_core::easing::{ease, EasingDirection, EasingStyle};
use placewright_core::value::{UDim, UDim2};
use placewright_core::InstanceId;

use crate::solve::{lengths, with_aspect, Solver};
use crate::style::{Aspect, Layout, LayoutKind};
use crate::tree::Item;

/// Where the children of a node go in its room.
#[derive(Debug, Default)]
pub(crate) struct Arranged {
    pub items: Vec<Item>,
    /// How far right and down they reach.
    pub extent: [f32; 2],
    /// Where a table's cells go in each of its rows.
    pub cells: Vec<(usize, Vec<Item>)>,
}

/// Where a `UIPageLayout` is among its pages.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Page {
    pub current: Option<InstanceId>,
    /// The place it slides from, and how long it has.
    pub from: f32,
    pub elapsed: f32,
    pub sliding: bool,
    /// Where it was last shown.
    pub shown: f32,
}

/// Every `UIPageLayout`, and what the layouts found out for scripts to read.
#[derive(Debug, Default)]
pub(crate) struct Pages {
    pub states: HashMap<InstanceId, Page>,
    /// The size of what each layout arranged, and a grid's cell size and count.
    pub contents: HashMap<InstanceId, [f32; 2]>,
    pub cells: HashMap<InstanceId, ([f32; 2], [f32; 2])>,
}

/// Where something of `size` starts in `room`.
fn aligned(align: i8, room: f32, size: f32) -> f32 {
    match align {
        -1 => 0.0,
        0 => (room - size) / 2.0,
        _ => room - size,
    }
}

/// How a flex alignment spreads the room left over among `count` things: the space
/// before the first, and that added between each two.
fn spread(flex: u32, left: f32, count: usize) -> Option<(f32, f32)> {
    let count = count as f32;
    if left < 0.0 && flex != 0 {
        return Some((0.0, 0.0));
    }
    match flex {
        2 => Some((left / count / 2.0, left / count)),
        3 if count > 1.0 => Some((0.0, left / (count - 1.0))),
        3 => Some((0.0, 0.0)),
        4 => Some((left / (count + 1.0), left / (count + 1.0))),
        _ => None,
    }
}

struct ListRule {
    padding: UDim,
    flex: [u32; 2],
    line_align: u32,
    wraps: bool,
}

impl Solver<'_> {
    /// Places the objects in a node in its `room`. A side that is `open` grows with
    /// what is in it, so nothing is spread or broken into lines along it.
    pub fn arrange(
        &mut self,
        index: usize,
        room: [f32; 2],
        open: [bool; 2],
        scale: f32,
    ) -> Arranged {
        let node = self.tree.get(index);
        if let Some(cells) = &node.cells {
            return Arranged {
                extent: extent(cells),
                items: cells.clone(),
                cells: Vec::new(),
            };
        }
        let objects = self.tree.objects_in(index);
        let Some((id, layout)) = self.tree.get(index).parts.layout.clone() else {
            let items: Vec<Item> = objects
                .into_iter()
                .map(|(child, _)| {
                    let (at, size) = self.own_box(child, room, scale);
                    (child, at, size)
                })
                .collect();
            let shown: Vec<Item> = items
                .iter()
                .filter(|(child, _, _)| self.shows(*child) && !self.is_path(*child))
                .copied()
                .collect();
            return Arranged {
                extent: extent(&shown),
                items,
                cells: Vec::new(),
            };
        };
        // One that is hidden, or in a folder, is not the layout's to place.
        let (mut ours, others): (Vec<_>, Vec<_>) = objects
            .into_iter()
            .partition(|(child, direct)| *direct && self.shows(*child));
        ours.sort_by(|(a, _), (b, _)| {
            let (Some(a), Some(b)) = (self.tree.object(*a), self.tree.object(*b)) else {
                return std::cmp::Ordering::Equal;
            };
            if layout.by_name {
                a.name.cmp(&b.name)
            } else {
                a.layout_order.cmp(&b.layout_order)
            }
        });
        let ours: Vec<usize> = ours.into_iter().map(|(child, _)| child).collect();
        let (mut arranged, content) = match layout.what {
            LayoutKind::List {
                padding,
                flex,
                line_align,
                wraps,
            } => {
                let rule = ListRule {
                    padding,
                    flex,
                    line_align,
                    wraps,
                };
                self.list(&ours, &layout, &rule, room, open, scale)
            }
            LayoutKind::Grid {
                cell,
                padding,
                most,
                from_end,
                aspect,
            } => {
                let rule = (cell, padding, most, from_end, aspect);
                self.grid(id, &ours, &layout, rule, room, open, scale)
            }
            LayoutKind::Table {
                padding,
                fill,
                columns_first,
            } => self.table(
                &ours,
                &layout,
                (padding, fill, columns_first),
                room,
                open,
                scale,
            ),
            LayoutKind::Page {
                padding, circular, ..
            } => self.pages(id, &ours, &layout, padding, circular, room, scale),
        };
        arranged.extent = content;
        self.pages.contents.insert(id, content);
        for (child, _) in others {
            let (at, size) = self.own_box(child, room, scale);
            arranged.items.push((child, at, size));
        }
        arranged
    }

    fn shows(&self, index: usize) -> bool {
        self.tree.object(index).is_some_and(|o| o.visible)
    }

    fn list(
        &mut self,
        ours: &[usize],
        layout: &Layout,
        rule: &ListRule,
        room: [f32; 2],
        open: [bool; 2],
        scale: f32,
    ) -> (Arranged, [f32; 2]) {
        let main = layout.axis;
        let cross = 1 - main;
        let gap = rule.padding.length(room[main], scale);
        let mut sizes: Vec<[f32; 2]> = Vec::with_capacity(ours.len());
        for &child in ours {
            sizes.push(self.measure(child, room, scale));
        }
        // Broken into lines.
        let mut lines: Vec<std::ops::Range<usize>> = Vec::new();
        let mut start = 0;
        let mut along = 0.0;
        for (at, size) in sizes.iter().enumerate() {
            let more = if at == start { 0.0 } else { gap } + size[main];
            let breaks = rule.wraps && !open[main] && at > start;
            if breaks && along + more > room[main] + 0.01 {
                lines.push(start..at);
                start = at;
                along = size[main];
            } else {
                along += more;
            }
        }
        if start < sizes.len() {
            lines.push(start..sizes.len());
        }
        // Each line's items grow or shrink into the room along it.
        let mut thick: Vec<f32> = Vec::with_capacity(lines.len());
        let mut before: Vec<(f32, f32)> = Vec::with_capacity(lines.len());
        let mut longest = 0.0_f32;
        for line in &lines {
            let count = line.len();
            let gaps = gap * (count.saturating_sub(1)) as f32;
            let used = |sizes: &[[f32; 2]]| {
                sizes[line.clone()].iter().map(|s| s[main]).sum::<f32>() + gaps
            };
            let left = room[main] - used(&sizes);
            if !open[main] && left.abs() > 0.01 {
                let weights: Vec<f32> = line
                    .clone()
                    .map(|at| {
                        let flex = self.tree.get(ours[at]).parts.flex;
                        let (grow, shrink) = match flex {
                            Some(flex) => (flex.grow, flex.shrink),
                            None if rule.flex[main] == 1 => (1.0, 1.0),
                            None => (0.0, 0.0),
                        };
                        if left > 0.0 {
                            grow
                        } else {
                            shrink * sizes[at][main]
                        }
                    })
                    .collect();
                let whole: f32 = weights.iter().sum();
                if whole > 0.0 {
                    for (at, weight) in line.clone().zip(&weights) {
                        let size = sizes[at][main] + left * weight / whole;
                        sizes[at][main] = size.max(0.0);
                    }
                }
            }
            let used = used(&sizes);
            longest = longest.max(used);
            let spaces = if open[main] {
                None
            } else {
                spread(rule.flex[main], room[main] - used, count)
            };
            before.push(
                spaces.unwrap_or((aligned(layout.align[main], room[main].max(0.0), used), 0.0)),
            );
            thick.push(
                sizes[line.clone()]
                    .iter()
                    .fold(0.0, |most, size| most.max(size[cross])),
            );
        }
        // The lines go across the room the other way.
        let gaps = gap * (lines.len().saturating_sub(1)) as f32;
        let mut total = thick.iter().sum::<f32>() + gaps;
        let mut between = 0.0;
        let mut at_cross = aligned(layout.align[cross], room[cross], total);
        if !open[cross] && !lines.is_empty() {
            let left = room[cross] - total;
            if rule.flex[cross] == 1 && left > 0.0 {
                let each = left / lines.len() as f32;
                thick.iter_mut().for_each(|t| *t += each);
                total = room[cross];
                at_cross = 0.0;
            } else if let Some((first, more)) = spread(rule.flex[cross], left, lines.len()) {
                at_cross = first;
                between = more;
            } else if rule.line_align == 4 && lines.len() == 1 && left > 0.0 {
                thick[0] = room[cross];
                at_cross = 0.0;
            }
        }
        if open[cross] {
            at_cross = 0.0;
        }
        let mut items = Vec::with_capacity(ours.len());
        for ((line, thick), (first, more)) in lines.iter().zip(&thick).zip(&before) {
            let mut along = if open[main] { 0.0 } else { *first };
            for at in line.clone() {
                let own = self.tree.get(ours[at]).parts.flex.map_or(0, |f| f.align);
                let align = if own == 0 { rule.line_align } else { own };
                if align == 4 || (align == 0 && rule.flex[cross] == 1) {
                    sizes[at][cross] = *thick;
                }
                let align = match align {
                    1 | 4 => -1,
                    2 => 0,
                    3 => 1,
                    _ => layout.align[cross],
                };
                let mut position = [0.0; 2];
                position[main] = along;
                position[cross] = at_cross + aligned(align, *thick, sizes[at][cross]);
                items.push((ours[at], position, sizes[at]));
                along += sizes[at][main] + gap + more;
            }
            at_cross += thick + gap + between;
        }
        let mut content = [0.0; 2];
        content[main] = longest;
        content[cross] = total;
        let arranged = Arranged {
            items,
            ..Arranged::default()
        };
        (arranged, content)
    }

    #[allow(clippy::too_many_arguments)]
    fn grid(
        &mut self,
        id: InstanceId,
        ours: &[usize],
        layout: &Layout,
        (cell, padding, most, from_end, aspect): (UDim2, UDim2, i64, [bool; 2], Option<Aspect>),
        room: [f32; 2],
        open: [bool; 2],
        scale: f32,
    ) -> (Arranged, [f32; 2]) {
        let main = layout.axis;
        let cross = 1 - main;
        let gap = lengths(padding, room, scale);
        let cell = lengths(cell, room, scale).map(|n| n.max(0.0));
        let cell = with_aspect(aspect, cell, room);
        let fit = ((room[main] + gap[main] + 0.01) / (cell[main] + gap[main]).max(1.0)).floor();
        let mut across = if open[main] {
            usize::MAX
        } else {
            (fit as usize).max(1)
        };
        if let Some(most) = usize::try_from(most).ok().filter(|most| *most > 0) {
            across = across.min(most);
        }
        let across = across.min(ours.len()).max(1);
        let lines = ours.len().div_ceil(across);
        let block = |count: usize, axis: usize| {
            (count as f32 * (cell[axis] + gap[axis]) - gap[axis]).max(0.0)
        };
        let mut counts = [0; 2];
        counts[main] = across.min(ours.len());
        counts[cross] = lines;
        let content = [0, 1].map(|axis| block(counts[axis], axis));
        let start = [0, 1].map(|axis| {
            if open[axis] {
                0.0
            } else {
                aligned(layout.align[axis], room[axis], content[axis])
            }
        });
        let items = ours
            .iter()
            .enumerate()
            .map(|(at, &child)| {
                let mut place = [0; 2];
                place[main] = at % across;
                place[cross] = at / across;
                let position = [0, 1].map(|axis| {
                    let nth = if from_end[axis] {
                        counts[axis] - 1 - place[axis]
                    } else {
                        place[axis]
                    };
                    start[axis] + nth as f32 * (cell[axis] + gap[axis])
                });
                (child, position, cell)
            })
            .collect();
        self.pages
            .cells
            .insert(id, (cell, counts.map(|count| count as f32)));
        let arranged = Arranged {
            items,
            ..Arranged::default()
        };
        (arranged, content)
    }

    fn table(
        &mut self,
        ours: &[usize],
        layout: &Layout,
        (padding, fill, columns_first): (UDim2, [bool; 2], bool),
        room: [f32; 2],
        open: [bool; 2],
        scale: f32,
    ) -> (Arranged, [f32; 2]) {
        // `line` is the axis the table's own children run along: they are stacked down
        // when they are rows.
        let (along, stacked) = if columns_first { (1, 0) } else { (0, 1) };
        let gap = lengths(padding, room, scale);
        let mut widths: Vec<f32> = Vec::new();
        let mut heights: Vec<f32> = Vec::new();
        let mut rows: Vec<Vec<usize>> = Vec::new();
        for &row in ours {
            let own = self.measure(row, room, scale);
            let mut cells: Vec<usize> = self
                .tree
                .objects_in(row)
                .into_iter()
                .filter(|(cell, direct)| *direct && self.shows(*cell))
                .map(|(cell, _)| cell)
                .collect();
            let order = |cell: usize| {
                self.tree
                    .object(cell)
                    .map(|o| (o.layout_order, o.name.clone()))
            };
            cells.sort_by(|a, b| match (order(*a), order(*b)) {
                (Some(a), Some(b)) if layout.by_name => a.1.cmp(&b.1),
                (Some(a), Some(b)) => a.0.cmp(&b.0),
                _ => std::cmp::Ordering::Equal,
            });
            let mut height = if cells.is_empty() { own[stacked] } else { 0.0 };
            for (at, &cell) in cells.iter().enumerate() {
                let size = self.measure(cell, room, scale);
                if at == widths.len() {
                    widths.push(0.0);
                }
                widths[at] = widths[at].max(size[along]);
                height = height.max(size[stacked]);
            }
            heights.push(height);
            rows.push(cells);
        }
        let total = |sizes: &[f32], gap: f32| {
            sizes.iter().sum::<f32>() + gap * sizes.len().saturating_sub(1) as f32
        };
        for (sizes, axis) in [(&mut widths, along), (&mut heights, stacked)] {
            let left = room[axis] - total(sizes, gap[axis]);
            if fill[axis] && !open[axis] && left > 0.0 && !sizes.is_empty() {
                let each = left / sizes.len() as f32;
                sizes.iter_mut().for_each(|size| *size += each);
            }
        }
        let mut content = [0.0; 2];
        content[along] = total(&widths, gap[along]);
        content[stacked] = total(&heights, gap[stacked]);
        let start = [0, 1].map(|axis| {
            if open[axis] {
                0.0
            } else {
                aligned(layout.align[axis], room[axis], content[axis])
            }
        });
        let mut arranged = Arranged::default();
        let mut down = start[stacked];
        for ((&row, cells), height) in ours.iter().zip(rows).zip(&heights) {
            let mut at = [0.0; 2];
            at[along] = start[along];
            at[stacked] = down;
            let mut size = [0.0; 2];
            size[along] = content[along];
            size[stacked] = *height;
            arranged.items.push((row, at, size));
            let mut x = 0.0;
            let cells = cells
                .into_iter()
                .zip(&widths)
                .map(|(cell, width)| {
                    let mut at = [0.0; 2];
                    at[along] = x;
                    let mut size = [0.0; 2];
                    size[along] = *width;
                    size[stacked] = *height;
                    x += width + gap[along];
                    (cell, at, size)
                })
                .collect();
            arranged.cells.push((row, cells));
            down += height + gap[stacked];
        }
        (arranged, content)
    }

    #[allow(clippy::too_many_arguments)]
    fn pages(
        &mut self,
        id: InstanceId,
        ours: &[usize],
        layout: &Layout,
        padding: UDim,
        circular: bool,
        room: [f32; 2],
        scale: f32,
    ) -> (Arranged, [f32; 2]) {
        let main = layout.axis;
        let step = room[main] + padding.length(room[main], scale);
        let ids: Vec<InstanceId> = ours.iter().map(|page| self.tree.get(*page).id).collect();
        let state = self.pages.states.entry(id).or_default();
        let current = state
            .current
            .and_then(|current| ids.iter().position(|id| *id == current));
        let at = current.unwrap_or(0);
        if current.is_none() {
            state.current = ids.first().copied();
            state.sliding = false;
        }
        let shown = if state.sliding {
            state.shown
        } else {
            at as f32
        };
        state.shown = shown;
        let count = ours.len() as f32;
        let mut content = [0.0_f32; 2];
        let items = ours
            .iter()
            .enumerate()
            .map(|(nth, &page)| {
                let size = self.measure(page, room, scale);
                let mut away = nth as f32 - shown;
                if circular && count > 1.0 {
                    away = (away + count / 2.0).rem_euclid(count) - count / 2.0;
                }
                let mut position =
                    [0, 1].map(|axis| aligned(layout.align[axis], room[axis], size[axis]));
                position[main] += away * step;
                content = [0, 1].map(|axis| content[axis].max(size[axis]));
                (page, position, size)
            })
            .collect();
        let arranged = Arranged {
            items,
            ..Arranged::default()
        };
        (arranged, content)
    }
}

impl Page {
    /// Moves a slide on by `seconds`. Returns whether it is over.
    pub fn advance(
        &mut self,
        seconds: f32,
        to: f32,
        length: f32,
        style: u32,
        direction: u32,
    ) -> bool {
        self.elapsed += seconds;
        let share = if length > 0.0 {
            (self.elapsed / length).min(1.0)
        } else {
            1.0
        };
        let style = EasingStyle::from_number(style).unwrap_or(EasingStyle::Quad);
        let direction = EasingDirection::from_number(direction).unwrap_or(EasingDirection::Out);
        let eased = ease(style, direction, f64::from(share)) as f32;
        self.shown = self.from + (to - self.from) * eased;
        self.sliding = share < 1.0;
        !self.sliding
    }
}

fn extent(items: &[Item]) -> [f32; 2] {
    items.iter().fold([0.0; 2], |most, (_, at, size)| {
        [most[0].max(at[0] + size[0]), most[1].max(at[1] + size[1])]
    })
}
