//! Turning the pages of a `UIPageLayout`.

use placewright_core::{DataModel, InstanceId, Value};

use crate::input::{Carries, Fire};
use crate::style::LayoutKind;
use crate::Gui;

/// Which page to turn to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Next,
    Previous,
    To(InstanceId),
    Index(i64),
}

impl Gui {
    /// Turns a `UIPageLayout` to another page: it slides there if it is animated.
    /// Returns what to fire.
    pub fn turn_page(&mut self, model: &mut DataModel, layout: InstanceId, to: Turn) -> Vec<Fire> {
        self.follow(model);
        let mut fires = Vec::new();
        let Some(owner) = self
            .tree
            .find(layout)
            .and_then(|index| self.tree.owner(index))
        else {
            return fires;
        };
        let pages = self.page_order(owner);
        let Some((
            _,
            LayoutKind::Page {
                circular, animated, ..
            },
        )) = self
            .tree
            .get(owner)
            .parts
            .layout
            .clone()
            .map(|(id, layout)| (id, layout.what))
        else {
            return fires;
        };
        if pages.is_empty() {
            return fires;
        }
        let count = pages.len() as i64;
        let state = self.pages.states.entry(layout).or_default();
        let now = state
            .current
            .and_then(|current| pages.iter().position(|page| *page == current))
            .unwrap_or(0) as i64;
        let wanted = match to {
            Turn::Next => now + 1,
            Turn::Previous => now - 1,
            Turn::Index(index) => index,
            Turn::To(page) => match pages.iter().position(|p| *p == page) {
                Some(at) => at as i64,
                None => return fires,
            },
        };
        let turns = matches!(to, Turn::Next | Turn::Previous);
        let target = if circular && turns {
            wanted.rem_euclid(count)
        } else {
            wanted.clamp(0, count - 1)
        };
        if target == now {
            return fires;
        }
        let from = pages[now as usize];
        let page = pages[target as usize];
        // Round the end of a circle the way it was turned.
        let shown = if state.sliding {
            state.shown
        } else {
            now as f32
        };
        state.from = shown + (target - if circular && turns { wanted } else { target }) as f32;
        state.shown = state.from;
        state.current = Some(page);
        state.elapsed = 0.0;
        state.sliding = animated;
        let value = Value::Instance(Some(page));
        let _ = model.set_unchecked(layout, "CurrentPage", value);
        for (signal, page) in [("PageLeave", from), ("PageEnter", page)] {
            fires.push(Fire {
                target: layout,
                signal,
                carries: Carries::Instance(page),
            });
        }
        if !animated {
            fires.push(Fire {
                target: layout,
                signal: "Stopped",
                carries: Carries::Instance(page),
            });
        }
        self.tree.disturb(owner);
        fires
    }

    /// The page beside another, round the end of a circle.
    pub(crate) fn page_after(
        &self,
        layout: InstanceId,
        page: InstanceId,
        to: Turn,
    ) -> Option<InstanceId> {
        let owner = self.tree.owner(self.tree.find(layout)?)?;
        let pages = self.page_order(owner);
        let at = pages.iter().position(|known| *known == page)?;
        let circular = matches!(
            &self.tree.get(owner).parts.layout,
            Some((_, layout)) if matches!(layout.what, LayoutKind::Page { circular: true, .. })
        );
        let next = match to {
            Turn::Next if at + 1 == pages.len() && circular => 0,
            Turn::Next => at + 1,
            Turn::Previous if at == 0 && circular => pages.len() - 1,
            Turn::Previous => at.checked_sub(1)?,
            _ => return None,
        };
        pages.get(next).copied().filter(|next| *next != page)
    }

    /// The pages of the layout in `owner`, in order.
    fn page_order(&self, owner: usize) -> Vec<InstanceId> {
        let by_name = matches!(&self.tree.get(owner).parts.layout, Some((_, l)) if l.by_name);
        let mut pages: Vec<usize> = self
            .tree
            .objects_in(owner)
            .into_iter()
            .filter(|(page, direct)| {
                *direct && self.tree.object(*page).is_some_and(|object| object.visible)
            })
            .map(|(page, _)| page)
            .collect();
        pages.sort_by(|a, b| {
            let (Some(a), Some(b)) = (self.tree.object(*a), self.tree.object(*b)) else {
                return std::cmp::Ordering::Equal;
            };
            if by_name {
                a.name.cmp(&b.name)
            } else {
                a.layout_order.cmp(&b.layout_order)
            }
        });
        pages
            .into_iter()
            .map(|page| self.tree.get(page).id)
            .collect()
    }

    /// Moves what moves by itself on by `seconds`: pages that slide and the caret that
    /// blinks. Returns what to fire.
    pub fn advance(&mut self, seconds: f32) -> Vec<Fire> {
        self.blink(seconds);
        let mut fires = self.pass(seconds);
        let sliding: Vec<InstanceId> = self
            .pages
            .states
            .iter()
            .filter(|(_, state)| state.sliding)
            .map(|(id, _)| *id)
            .collect();
        for layout in sliding {
            let owner = self
                .tree
                .find(layout)
                .and_then(|index| self.tree.owner(index));
            let Some(owner) = owner else {
                self.pages.states.remove(&layout);
                continue;
            };
            let pages = self.page_order(owner);
            let kind = match &self.tree.get(owner).parts.layout {
                Some((_, layout)) => layout.what.clone(),
                None => continue,
            };
            let LayoutKind::Page {
                seconds: length,
                style,
                direction,
                ..
            } = kind
            else {
                continue;
            };
            let Some(state) = self.pages.states.get_mut(&layout) else {
                continue;
            };
            let to = state
                .current
                .and_then(|current| pages.iter().position(|page| *page == current))
                .unwrap_or(0) as f32;
            if state.advance(seconds, to, length, style, direction) {
                if let Some(page) = state.current {
                    fires.push(Fire {
                        target: layout,
                        signal: "Stopped",
                        carries: Carries::Instance(page),
                    });
                }
            }
            self.tree.disturb(owner);
        }
        fires
    }
}
