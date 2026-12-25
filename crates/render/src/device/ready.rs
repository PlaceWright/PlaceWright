//! Readying what frames need: the pipelines on the host's runner or here, the
//! terrain's chunks and the grass near the camera.

use crate::device::wgpu_renderer::WgpuRenderer;
use crate::terrain::grass::Reach;
use crate::Frame;

impl WgpuRenderer {
    /// Starts each pipeline not yet started elsewhere, if there is somewhere. A browser
    /// compiles only so many at once, and slower the more there are, so there those that
    /// frames wait for come first, the terrain's among them if `terrain`, and the rest
    /// once none of them is left.
    pub(super) fn start_pipelines(&mut self, terrain: bool) {
        let Some(away) = &self.away else {
            return;
        };
        self.plain.made.start(away);
        self.sky.start(away);
        self.shadow.start(away);
        self.gui.start(away);
        self.patterned.made.start(away);
        if cfg!(target_arch = "wasm32") {
            if terrain {
                self.terrain.start(away);
            }
            self.effects.start_wanted(away);
            self.post.start_wanted(away);
            let first = [self.plain.made.waits(), self.sky.waits()];
            let then = [
                self.shadow.waits(),
                self.gui.waits(),
                self.patterned.made.waits(),
            ];
            if first.contains(&true) || then.contains(&true) || (terrain && self.terrain.waits()) {
                return;
            }
        }
        self.terrain.start(away);
        for later in [
            &mut self.vignette,
            &mut self.pointer,
            &mut self.pointer_last,
            &mut self.stretch,
        ] {
            later.start(away);
        }
        self.effects.start(away);
        self.post.start(away);
    }

    /// The pipelines, the terrain's among them if `terrain`, that are not yet ready,
    /// after taking in those the runner has finished.
    pub(super) fn pipelines_waiting(&mut self, terrain: bool) -> usize {
        let mut waiting = 0;
        for later in [
            &mut self.sky,
            &mut self.vignette,
            &mut self.pointer,
            &mut self.pointer_last,
            &mut self.stretch,
        ] {
            waiting += usize::from(!later.poll());
        }
        waiting += usize::from(!self.shadow.poll());
        waiting += usize::from(!self.gui.poll());
        waiting += usize::from(!self.effects.poll());
        waiting += usize::from(!self.post.poll());
        for blocks in [&mut self.plain, &mut self.patterned] {
            waiting += usize::from(!blocks.poll());
        }
        if terrain {
            waiting += usize::from(!self.terrain.poll());
        }
        waiting
    }

    /// Makes here the pipelines not yet ready while `more` says so, one at a time in
    /// the order the picture needs them, the terrain's if `terrain`: any the
    /// runner has been given by waiting for it.
    pub(super) fn make_pipelines(&mut self, terrain: bool, more: &mut dyn FnMut() -> bool) {
        if self.sky.waits() && more() {
            self.sky.now();
        }
        if self.plain.made.waits() && more() {
            self.plain.made.now();
        }
        if terrain && self.terrain.waits() && more() {
            self.terrain.now();
        }
        if self.shadow.waits() && more() {
            self.shadow.now();
        }
        if self.gui.waits() && more() {
            self.gui.now();
        }
        if self.effects.waits() && more() {
            self.effects.now();
        }
        while self.post.waits() && more() {
            self.post.now();
        }
        for later in [
            &mut self.vignette,
            &mut self.pointer,
            &mut self.pointer_last,
            &mut self.stretch,
        ] {
            if later.waits() && more() {
                later.now();
            }
        }
        if self.patterned.made.waits() && more() {
            self.patterned.made.now();
        }
    }

    /// Readies all `frame` needs, as a frame of a host that does not ready frames
    /// itself does before it is drawn: the grass near the camera a few chunks a
    /// frame, and all else at once.
    pub(super) fn ready_all(&mut self, frame: &Frame) {
        let terrain = frame.terrain.as_ref();
        self.effects.want(frame.effects.as_ref());
        self.post.want(&frame.post, &self.detail);
        self.make_pipelines(terrain.is_some(), &mut || true);
        self.models.prepare_all(&self.device, &frame.blocks);
        for view in &frame.viewports {
            self.models.prepare_all(&self.device, &view.frame.blocks);
        }
        self.highlights.prepare_all(frame);
        self.adorns.ready_all(&frame.adorns);
        self.terrain
            .upload(&self.device, &self.queue, terrain, &mut || true);
        let (eye, reach) = (frame.camera.transform.position, self.grass_reach());
        self.terrain
            .follow_grass(&self.device, terrain, eye, reach, None);
    }

    /// How far grass is drawn.
    pub(super) fn grass_reach(&self) -> Reach {
        Reach {
            full: self.detail.grass_full,
            most: self.detail.grass_reach,
        }
    }
}
