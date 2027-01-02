# The IK place

`fixtures/places/20-ik/IK.rbxlx` is the Baseplate, made larger, with three rows of stations before the spawn, each under a sign that says what it shows. It opens and plays in Studio as it does here.

```
placewright-player fixtures/places/20-ik/IK.rbxlx
```

The rigs are plain blocks of ours in the R15 build. Their `IKControl`s are in the place, under each rig's `AnimationController` or `Humanoid`; a server script moves the targets and no script turns a joint. Each client plays `ReplicatedStorage.Sway` on the rigs, so what no control holds goes on swaying. Any target can be dragged, and goes on its way 3 seconds after it is let go. A yellow button before a station changes its values, and shows what they are.

| `Workspace.Stations` | What it should do |
|---|---|
| `Transform` | The left hand goes to the plate and lies along it. The button turns `Enabled` off, and the arm sways again |
| `Position` | The left hand goes round with the ball, a little off its middle as the arm sways, as in Studio |
| `Rotation` | The left hand turns as the plate beside it does, and stays where the sway has it |
| `LookAt` | The waist and the neck share the turn, and the face is to the ball |
| `Pole` | The hand stays on its ball while the elbow goes to the side the green ball is on. With no `Pole` the elbow stays where the sway has it |
| `Weight` | The hand is on the ball at 1, sways at 0, and is between at 0.5 |
| `SmoothTime` | The ball jumps every 1.5 seconds. The hand jumps with it at 0, and takes longer with a longer time |
| `Priority` | Two controls on one arm, red and blue: the hand is at the ball of the higher, and the button changes which that is |
| `Offsets` | The tip of the stick is at the red ball by `EndEffectorOffset`, and the left hand 1 stud above the blue one by `Offset`. Without them each hand is at its ball |
| `Steps` | Each foot stands on its own step as it rises and falls. The knees bend forwards, to the green balls ahead, which are the `Pole`s: the rig has no limits, so without them a knee may bend backwards |
| `Limits` | Two arms follow balls that go round the shoulder. `Limited` has a `BallSocketConstraint` of 50 degrees on its shoulder and a `HingeConstraint` from 0 to 130 on its elbow: it stops where the ball goes behind it, and `Free` goes on. The button turns the constraints off |
| `Tail` | Eight `AnimationConstraint`s in a row, whose tip is at the ball |
| `Bones` | A mesh with six bones, whose tip is at the ball. Each client makes the mesh and its control by a script, as the mesh is no file's |
| `You` | Your character looks at the lamp over the way while it is ahead of you, and points at it with its right arm once you press the button. The server makes both controls, so every player sees them |

`crates/player/src/tests/ik_place.rs` joins it, checks on both sides that the chains are at their targets, and presses the buttons.
