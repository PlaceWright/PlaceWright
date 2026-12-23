//! An animation file, for the tests of what reads, packs and plays one.

/// A `KeyframeSequence` as Studio writes one: the right arm goes up in half a second,
/// where the keyframe `Up` has the marker `Strike`, and stays there as long again.
pub const RAISE: &str = r#"<roblox version="4">
<Item class="KeyframeSequence" referent="A">
  <Properties><string name="Name">Raise</string><bool name="Loop">true</bool><token name="Priority">2</token></Properties>
  <Item class="Keyframe" referent="B">
    <Properties><string name="Name">Keyframe</string><float name="Time">0</float></Properties>
    <Item class="Pose" referent="C"><Properties><string name="Name">RightUpperArm</string>
      <CoordinateFrame name="CFrame"><X>0</X><Y>0</Y><Z>0</Z><R00>1</R00><R01>0</R01><R02>0</R02><R10>0</R10><R11>1</R11><R12>0</R12><R20>0</R20><R21>0</R21><R22>1</R22></CoordinateFrame>
      <float name="Weight">1</float></Properties></Item>
  </Item>
  <Item class="Keyframe" referent="D">
    <Properties><string name="Name">Up</string><float name="Time">0.5</float></Properties>
    <Item class="KeyframeMarker" referent="E"><Properties><string name="Name">Strike</string><string name="Value">hard</string></Properties></Item>
    <Item class="Pose" referent="F"><Properties><string name="Name">RightUpperArm</string>
      <CoordinateFrame name="CFrame"><X>0</X><Y>0</Y><Z>0</Z><R00>1</R00><R01>0</R01><R02>0</R02><R10>0</R10><R11>0</R11><R12>-1</R12><R20>0</R20><R21>1</R21><R22>0</R22></CoordinateFrame>
      <float name="Weight">1</float></Properties></Item>
  </Item>
  <Item class="Keyframe" referent="G">
    <Properties><string name="Name">End</string><float name="Time">1</float></Properties>
    <Item class="Pose" referent="H"><Properties><string name="Name">RightUpperArm</string>
      <CoordinateFrame name="CFrame"><X>0</X><Y>0</Y><Z>0</Z><R00>1</R00><R01>0</R01><R02>0</R02><R10>0</R10><R11>0</R11><R12>-1</R12><R20>0</R20><R21>1</R21><R22>0</R22></CoordinateFrame>
      <float name="Weight">1</float></Properties></Item>
  </Item>
</Item></roblox>"#;

/// An `AnimationGraphDefinition` as a file holds one: asset 42, laid over nothing by as
/// much as its parameter `Lift` says, which starts at 0.
pub const GRAPH: &str = r#"<roblox version="4">
<Item class="AnimationGraphDefinition" referent="A">
  <Properties><string name="Name">Lifting</string><token name="Priority">2</token>
    <BinaryString name="AttributesSerialize">AQAAAAQAAABMaWZ0BgAAAAAAAAAA</BinaryString></Properties>
  <Item class="AnimationNodeDefinition" referent="B">
    <Properties><string name="Name">Output</string><token name="NodeType">6</token></Properties>
    <Item class="ObjectValue" referent="C"><Properties><string name="Name">Pose</string><Ref name="Value">D</Ref></Properties></Item>
  </Item>
  <Item class="AnimationNodeDefinition" referent="D">
    <Properties><string name="Name">Over</string><token name="NodeType">2</token></Properties>
    <Item class="ObjectValue" referent="E"><Properties><string name="Name">Over</string><Ref name="Value">G</Ref></Properties></Item>
    <Item class="ObjectValue" referent="F"><Properties><string name="Name">Weight</string><Ref name="Value">I</Ref></Properties></Item>
  </Item>
  <Item class="AnimationNodeDefinition" referent="G">
    <Properties><string name="Name">Raise</string><token name="NodeType">5</token>
      <BinaryString name="AttributesSerialize">AQAAAAsAAABBbmltYXRpb25JZAIPAAAAcmJ4YXNzZXRpZDovLzQy</BinaryString></Properties>
  </Item>
  <Item class="AnimationValueNodeDefinition" referent="H">
    <Properties><string name="Name">Clamped</string><token name="NodeType">1</token>
      <BinaryString name="AttributesSerialize">AQAAAAoAAABFeHByZXNzaW9uAhYAAABtYXRoLmNsYW1wKExpZnQsIDAsIDEp</BinaryString></Properties>
    <Item class="AnimationValueOutputDefinition" referent="I"><Properties><string name="Name">Value</string></Properties></Item>
  </Item>
</Item></roblox>"#;
