//! What a script asks of an effect by a method, on its way to whatever shows it.

use crate::InstanceId;

/// One thing asked of an effect.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EffectCommand {
    /// `ParticleEmitter:Emit`: gives off this many particles at once.
    Emit { emitter: InstanceId, count: u32 },
    /// `Clear` of a `ParticleEmitter` or a `Trail`: lets go of all there is of it.
    Clear { effect: InstanceId },
    /// `Beam:SetTextureOffset`: puts the texture this share of a cycle along.
    TextureOffset { beam: InstanceId, offset: f32 },
}
