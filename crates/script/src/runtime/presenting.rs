//! What a host plays and shows of a runtime, and what it tells it: animations, effects,
//! sounds, input, the interface and the camera.

use placewright_core::input::{InputEvent, MouseBehavior};
use placewright_core::InstanceId;

use crate::interface::input;
use crate::runtime::{OutputLevel, Runtime};
use crate::world::camera::{self, CameraView};

impl Runtime {
    /// Makes a clip loadable by scripts under a content name: an `Animation` whose
    /// `AnimationId` is that name gives it to `Animator:LoadAnimation`. The bundled
    /// clips are known from the start, under the names in `placewright_rig::bundled`.
    /// The documented ways of writing one asset id name one clip: a clip added as
    /// `rbxassetid://123` loads for `http://www.roblox.com/asset/?id=123` too.
    pub fn add_animation(&self, name: &str, clip: placewright_rig::Clip) {
        self.shared.animation.add_clip(name, clip);
    }

    /// Says the host answers for the animations scripts and places name that the
    /// runtime does not have: from now on [`take_wanted_animations`](Self::take_wanted_animations)
    /// gives their ids and the host gives each back with
    /// [`animation_loaded`](Self::animation_loaded). Without a host that does, an id
    /// nobody added names nothing. The host says so at startup.
    pub fn feed_animations(&self) {
        crate::playback::animation::feed(&self.shared);
    }

    /// The ids of the animations to load, asked for since this was last called.
    pub fn take_wanted_animations(&self) -> Vec<String> {
        crate::playback::animation::take_wanted(&self.shared)
    }

    /// Gives the runtime an animation it asked for, or says why there is none. The
    /// tracks loaded from it go on from there, and the threads that wait for it are
    /// resumed.
    pub fn animation_loaded(&self, id: &str, asset: Result<crate::AnimationAsset, String>) {
        crate::playback::animation::loaded(&self.shared, id, asset);
        self.resumption_point();
    }

    /// What each track of an `Animator` that plays or still fades out is doing: what
    /// a server tells the clients that do not play on it themselves.
    pub fn animator_tracks(&self, animator: InstanceId) -> Vec<crate::TrackMirror> {
        use crate::playback::animation::{tracks_of, Whose};
        tracks_of(&self.shared, animator, Whose::All)
    }

    /// As [`animator_tracks`](Self::animator_tracks), without the tracks that follow
    /// another side's: what a client tells its server of the `Animator` of its own
    /// character, and the server that client.
    pub fn own_animator_tracks(&self, animator: InstanceId) -> Vec<crate::TrackMirror> {
        use crate::playback::animation::{tracks_of, Whose};
        tracks_of(&self.shared, animator, Whose::Own)
    }

    /// Every `Animator` that has loaded a track and is still there.
    pub fn animators(&self) -> Vec<InstanceId> {
        self.shared.animation.animators()
    }

    /// Every `Animator` whose rig an `IKControl` posed in the last step. Another side with
    /// the same control poses its own copy, so it is not told where the joints hold the
    /// parts.
    pub fn animators_controlled(&self) -> Vec<InstanceId> {
        self.shared.animation.animators_controlled()
    }

    /// Makes an `Animator` play what the other side's copy of it plays, as told by
    /// [`animator_tracks`](Self::animator_tracks) there: a server's copy of a
    /// character follows the client that owns it. See `TrackMirror`.
    pub fn mirror_tracks(&self, animator: InstanceId, tracks: &[crate::TrackMirror]) {
        crate::playback::animation::mirror(&self.shared, animator, tracks);
    }

    /// What scripts asked of effects since the last time, for whatever shows them. A
    /// runtime whose host never asks keeps none.
    pub fn take_effect_commands(&self) -> Vec<placewright_core::effects::EffectCommand> {
        crate::playback::effects::take(&self.shared)
    }

    /// Something a script of the server asked of an effect: it is shown here as if a
    /// script here had asked.
    pub fn hear_effect_command(&self, command: placewright_core::effects::EffectCommand) {
        crate::playback::effects::ask(&self.shared, command);
    }

    /// What scripts have drawn into each `WireframeHandleAdornment`, for whatever shows
    /// them.
    pub fn wires(&self) -> std::cell::Ref<'_, placewright_core::adorn::Wires> {
        crate::world::wires::wires(&self.shared)
    }

    /// Says what is drawn of the adornments the pointer can take hold of, as whatever
    /// draws them does each frame. The pointer finds none until it has.
    pub fn set_handles(&self, handles: Vec<placewright_core::adorn::Handle>) {
        self.shared.handles.show(handles);
    }

    /// Sets off each `Explosion` that has entered `Workspace` since the last time and
    /// that `own` says is this side's to set off: one replicated from the other side
    /// has gone off there. A host calls it after each step, as the simulation crate's
    /// `step` does.
    pub fn set_off_explosions(&self, own: &dyn Fn(placewright_core::InstanceId) -> bool) {
        crate::playback::effects::explode(&self.shared, own);
    }

    /// Says the host plays this runtime's sounds: from now on
    /// [`take_sound_commands`](Self::take_sound_commands) gives what to play. A
    /// runtime whose host never says so keeps no commands, and its sounds still keep
    /// their state: `Playing`, `IsPlaying` and, once a clip's length is known, their
    /// time and `Ended`. The host says so at startup.
    pub fn hear_sounds(&self) {
        crate::playback::sound::hear(&self.shared);
    }

    /// Has `ContentProvider:PreloadAsync` wait for what the host says of each asset, with
    /// [`content_fetched`](Self::content_fetched). A runtime whose host never says so,
    /// as a game server's, shows nothing and has every asset at once.
    pub fn feed_content(&self) {
        crate::services::fed(&self.shared);
    }

    /// The assets scripts asked for ahead of need since this was last called.
    pub fn take_preloads(&self) -> Vec<crate::Preload> {
        crate::services::take_wanted(&self.shared)
    }

    /// Says how far the fetch of an asset has come: `None` as it begins, then whether it
    /// came. What waits for it goes on at the next step.
    pub fn content_fetched(&self, id: &str, came: Option<bool>) {
        crate::services::fetched(&self.shared, id, came);
    }

    /// Says how many assets are asked for and have not come, which scripts read as
    /// `ContentProvider.RequestQueueSize`.
    pub fn set_content_queue(&self, count: usize) {
        crate::services::queue(&self.shared, count);
    }

    /// What the host's output is to do since this was last called: load clips, read their
    /// waveforms, and play another mix. Every sound is looked at first, so a change a
    /// script made in the render step is in it. The host calls it once a frame.
    pub fn take_sound_commands(&self) -> Vec<placewright_sound::Command> {
        crate::playback::sound::take_commands(&self.shared)
    }

    /// Says the clip `content` names has loaded and is `seconds` long. From then on a
    /// `Sound` that plays it keeps time and ends, and each that names it has its
    /// `TimeLength` and `IsLoaded` set and fires `Loaded`.
    pub fn sound_loaded(&self, content: &str, seconds: f64) {
        crate::playback::sound::loaded(&self.shared, content, seconds);
        self.resumption_point();
    }

    /// Has `passed` seconds go by for every `VideoPlayer`, as the host does once a turn.
    /// `known` says what there is to know of a video by its content id: nothing until it
    /// has come, and then that it cannot be had, or its facts. It is asked only of those a
    /// player loads.
    pub fn play_videos(
        &self,
        passed: f64,
        known: &mut dyn FnMut(&str) -> Option<Result<placewright_core::video::Facts, ()>>,
    ) {
        crate::playback::video::pass(&self.shared, passed, known);
        self.resumption_point();
    }

    /// The videos players load or have loaded.
    pub fn videos(&self) -> Vec<crate::VideoLoaded> {
        crate::playback::video::loaded(&self.shared)
    }

    /// The `VideoPlayer` each `VideoDisplay` shows the picture of.
    pub fn video_displays(
        &self,
    ) -> std::collections::BTreeMap<placewright_core::InstanceId, placewright_core::InstanceId>
    {
        crate::playback::sound::wiring::update(&self.shared);
        self.shared.sound.wiring.borrow().displays()
    }

    /// Says what the host's output measures of the mix it plays, as the host does once a
    /// frame: how loud each sound is, what the analyzers hear, and the mixer's time. None
    /// for an output that plays nothing.
    pub fn sound_measured(&self, reading: Option<placewright_sound::Reading>) {
        crate::playback::sound::measured(&self.shared, reading);
    }

    /// Answers a [`Command::Waveform`](placewright_sound::Command::Waveform): the samples
    /// it asked for, or none if the clip cannot be had.
    pub fn waveform_read(&self, ticket: u64, samples: &[f32]) {
        crate::playback::sound::waveform(&self.shared, ticket, samples);
        self.resumption_point();
    }

    /// Reports something that happened to the keyboard, the mouse or the window.
    /// Scripts are told at the start of the next [`render_step`](Self::render_step),
    /// in the order the events were pushed.
    pub fn push_input(&self, event: InputEvent) {
        self.shared.input.push(event);
    }

    /// The local player's interface, for the host to draw as the last
    /// [`render_step`](Self::render_step) left it and to give fonts.
    pub fn gui(&self) -> std::cell::RefMut<'_, placewright_gui::Gui> {
        self.shared.gui.gui.borrow_mut()
    }

    /// Says how much of the top bar, from its left, the host's own buttons take, in
    /// pixels: `GuiService.TopbarInset` and what is kept to it begin after that.
    pub fn take_of_bar(&self, pixels: f32) {
        self.shared.gui.gui.borrow_mut().taken_of_bar = pixels;
    }

    /// Tells every player something from whoever hosts the game, from a server: a line of
    /// the system's in the chat, or a notification for a player who sees no chat.
    pub fn announce(&self, text: &str) {
        placewright_chat::announce(&self.shared.model.borrow(), text);
    }

    /// Shows the player a notification of the engine's own, whole however long its text
    /// is, for so many seconds.
    pub fn notify(&self, title: &str, text: &str, seconds: f64) {
        let shown =
            crate::interface::core_gui::notify(&self.lua, &self.shared, title, text, seconds);
        if let Err(error) = shown {
            self.output(OutputLevel::Warn, &format!("no notification: {error}"));
        }
    }

    /// Leaves the chat out of the game, as its developer chose: nothing of it is ever
    /// shown, and no script turns it on.
    pub fn leave_out_chat(&self) {
        crate::interface::core_gui::leave_out_chat(&self.shared);
    }

    /// Leaves the list of players out of the game: scripts read it as off and cannot turn
    /// it on. Whoever installs the default scripts leaves out the one that shows it.
    pub fn leave_out_player_list(&self) {
        crate::interface::core_gui::leave_out_player_list(&self.shared);
    }

    /// Says which locale the machine is set to, as the system names it: what
    /// `LocalizationService.SystemLocaleId` reads. The host does it at startup.
    pub fn set_locale(&self, locale: &str) {
        crate::localization::set_system(&self.shared, locale);
    }

    /// Says which locale a player's machine is set to, which gives its
    /// `Player.LocaleId` and the country it is in.
    pub fn set_player_locale(&self, player: InstanceId, locale: &str) {
        crate::localization::set_player(&self.shared, player, locale);
    }

    /// Says which level of graphics quality the player chose, 1 to 10, or none to have it
    /// picked: `UserGameSettings.SavedQualityLevel`.
    pub fn set_quality(&self, level: Option<u8>) {
        crate::runtime::settings::quality(&self.shared, level);
    }

    /// The number of the `ScreenOrientation` item the game wants a hand-held screen held
    /// in, for a host that can lock it.
    pub fn screen_orientation(&self) -> u32 {
        crate::interface::core_gui::orientation(&self.shared)
    }

    /// Where the player hears every `Sound` from: what `SoundService:SetListener` was given,
    /// or what the service's properties say. None if that is an object and there is none.
    pub fn listener(&self) -> Option<placewright_core::value::CFrame> {
        crate::playback::sound::listener(&self.shared, &self.shared.model.borrow())
    }

    /// Whether scripts want the top bar shown, which the host's own button is in:
    /// `StarterGui:SetCore("TopbarEnabled")`.
    pub fn has_top_bar(&self) -> bool {
        crate::interface::core_gui::has_bar(&self.shared)
    }

    /// Whether the player may reset the character now: there is one, and scripts have not
    /// turned it off with `StarterGui:SetCore("ResetButtonCallback")`.
    pub fn can_reset(&self) -> bool {
        crate::interface::core_gui::can_reset(&self.shared)
    }

    /// The player asked to reset the character: it dies, or what scripts put in place of
    /// that is told.
    pub fn reset_character(&self) {
        crate::interface::core_gui::reset(&self.shared);
        self.resumption_point();
    }

    /// Whether a finger that taps there, in the viewport's pixels, begins to type in a
    /// text box, for a host that must bring up its keyboard while it hears the tap.
    pub fn text_box_at(&self, pixel: [f32; 2]) -> bool {
        crate::interface::gui::text_box_at(&self.shared, pixel)
    }

    /// Whether the player is typing in a text box, so that the host keeps its on-screen
    /// keyboard up.
    pub fn is_typing(&self) -> bool {
        crate::interface::gui::is_typing(&self.shared)
    }

    /// What scripts asked the mouse to do: `UserInputService.MouseBehavior`. The host
    /// locks or frees the pointer to match.
    pub fn mouse_behavior(&self) -> MouseBehavior {
        input::mouse_behavior(&self.shared)
    }

    /// Whether scripts want the pointer shown: `UserInputService.MouseIconEnabled`.
    pub fn mouse_icon_enabled(&self) -> bool {
        input::mouse_icon_enabled(&self.shared)
    }

    /// The image scripts want as the mouse pointer: `UserInputService.MouseIcon`. Empty
    /// for the usual pointer.
    pub fn mouse_icon(&self) -> String {
        input::mouse_icon(&self.shared)
    }

    /// What changed of how hard the gamepads' motors are to run since this was last asked.
    pub fn take_rumble(&self) -> Vec<placewright_core::input::Rumble> {
        crate::interface::haptics::take(&self.shared)
    }

    /// Says how many of the pixels the host draws into a pixel of the interface is: the
    /// display's scale. Everything else the runtime is told or tells is in the
    /// interface's pixels: the viewport's size, the pointer, fingers. The interface is
    /// painted in the host's, so that it is sharp.
    pub fn set_display_scale(&self, scale: f32) {
        self.shared.gui.gui.borrow_mut().scale = scale;
    }

    /// Tells scripts the size of what the host draws into, in the interface's pixels:
    /// the current camera's `ViewportSize`. If the workspace has no current camera, its first
    /// `Camera` becomes the current one, or a new one is made. The property's change
    /// signals are delivered at the next resumption point.
    pub fn set_viewport_size(&self, size: [f32; 2]) {
        camera::set_viewport_size(&self.shared, size);
    }

    /// Says how far the picture goes on beyond the viewport's size, in the interface's
    /// pixels, left, above, right and below: beside a camera in a phone's screen. The
    /// viewport, the pointer and the interface keep clear of that, and only a `ScreenGui`
    /// whose `ScreenInsets` is `None` is as large as the picture.
    pub fn set_beyond(&self, beyond: [f32; 4]) {
        self.shared.camera.beyond.set(beyond);
    }

    /// What [`set_beyond`](Self::set_beyond) last said.
    pub fn beyond(&self) -> [f32; 4] {
        self.shared.camera.beyond.get()
    }

    /// The current camera as the host draws it: `Workspace.CurrentCamera` with its
    /// `CFrame` and `FieldOfView`. `None` if the workspace has no current camera.
    pub fn camera(&self) -> Option<CameraView> {
        camera::view(&self.shared)
    }
}
