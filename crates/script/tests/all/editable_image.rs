//! `EditableImage` as a script uses it, and what `AssetService` makes of images. What each
//! way of drawing comes to is tested beside the code that draws; here, what the methods
//! take and give, and what content of an image is.

mod support;

use placewright_core::made::Made;
use support::World;

const SETUP: &str = "
    local Assets = game:GetService('AssetService')
    local V = Vector2.new
    local RED, BLUE = Color3.new(1, 0, 0), Color3.new(0, 0, 1)
    local function at(image, x, y)
        local b = image:ReadPixelsBuffer(V(x, y), Vector2.one)
        return `{buffer.readu8(b, 0)} {buffer.readu8(b, 1)} {buffer.readu8(b, 2)} {buffer.readu8(b, 3)}`
    end
    local function new(x, y, color)
        local image = Assets:CreateEditableImage({Size = V(x, y)})
        if color then image:DrawRectangle(Vector2.zero, image.Size, color, 0, Enum.ImageCombineType.Overwrite) end
        return image
    end
    ";

fn ran(source: &str) -> World {
    let world = World::real();
    world.run(&format!("{SETUP}{source}"));
    world.steps(5);
    world.assert_no_errors();
    world
}

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    assert_eq!(ran(source).lines(), expected);
}

#[test]
fn an_image_is_made_blank_and_its_pixels_are_read_and_written() {
    prints(
        "print(Assets:CreateEditableImage().Size, new(3, 2).ClassName)
        local image = new(3, 2)
        print(image.Size, at(image, 2, 1))
        local pixels = buffer.create(2 * 2 * 4)
        buffer.writeu32(pixels, 4, 0xff030201)
        buffer.writeu32(pixels, 8, 0x80060504)
        image:WritePixelsBuffer(V(1, 0), V(2, 2), pixels)
        print(at(image, 2, 0), at(image, 1, 1), at(image, 0, 0))
        print(buffer.tostring(image:ReadPixelsBuffer(V(1, 0), V(2, 2))) == buffer.tostring(pixels))
        print(buffer.len(image:ReadPixelsBuffer(Vector2.zero, image.Size)))",
        &[
            "512, 512 EditableImage",
            "3, 2 0 0 0 0",
            "1 2 3 255 4 5 6 128 0 0 0 0",
            "true",
            "24",
        ],
    );
}

#[test]
fn shapes_are_drawn_with_what_is_left_out_as_documented() {
    prints(
        "local image = new(9, 9)
        image:DrawCircle(V(4, 4), 2, RED)
        print(at(image, 4, 4), at(image, 0, 0))
        image:DrawLine(V(0, 8), V(8, 8), BLUE, 0.5)
        print(at(image, 5, 8), at(image, 5, 7))
        image:DrawRectangle(V(7, 0), V(9, 2), BLUE)
        print(at(image, 8, 1), at(image, 8, 2), at(image, 6, 0))
        image:DrawRectangle(V(4, 4), V(1, 1), BLUE, 0.5, Enum.ImageCombineType.BlendSourceOver)
        print(at(image, 4, 4))
        image:DrawRectangle(V(4, 4), V(1, 1), RED, 1, Enum.ImageCombineType.Overwrite, Enum.ImageAlphaType.LockCanvasAlpha)
        print(at(image, 4, 4))",
        &[
            "255 0 0 255 0 0 0 0",
            "0 0 255 128 0 0 0 0",
            "0 0 255 255 0 0 0 0 0 0 0 0",
            "128 0 128 255",
            "255 0 0 255",
        ],
    );
}

#[test]
fn an_image_is_drawn_on_another_and_on_itself() {
    prints(
        "local stamp = new(2, 1, RED)
        stamp:DrawRectangle(V(1, 0), V(1, 1), BLUE)
        local image = new(4, 4, Color3.new(1, 1, 1))
        image:DrawImage(V(1, 1), stamp)
        print(at(image, 1, 1), at(image, 2, 1), at(image, 3, 1))
        image:DrawImage(V(-1, 3), stamp)
        print(at(image, 0, 3), at(image, 1, 3))
        image:DrawImage(V(1, 0), image)
        print(at(image, 2, 1), at(image, 3, 1))
        local turned = new(4, 4)
        turned:DrawImageTransformed(V(2, 2), V(2, 4), 0, stamp, {SamplingMode = Enum.ResamplerMode.Pixelated})
        print(at(turned, 1, 0), at(turned, 2, 3))
        turned:DrawImageTransformed(V(2, 2), V(2, 4), 180, stamp, {SamplingMode = Enum.ResamplerMode.Pixelated, CombineType = Enum.ImageCombineType.Overwrite})
        print(at(turned, 1, 0), at(turned, 2, 3))
        turned:DrawImageTransformed(V(0, 0), V(1, 1), 0, stamp, {PivotPoint = V(0, 0), SamplingMode = Enum.ResamplerMode.Pixelated})
        print(at(turned, 0, 0), at(turned, 1, 0))",
        &[
            "255 0 0 255 0 0 255 255 255 255 255 255",
            "0 0 255 255 255 255 255 255",
            "255 0 0 255 0 0 255 255",
            "255 0 0 255 0 0 255 255",
            "0 0 255 255 255 0 0 255",
            "255 0 0 255 0 0 255 255",
        ],
    );
}

#[test]
fn an_image_is_thrown_onto_a_mesh_and_taken_from_one() {
    prints(
        "local mesh = Assets:CreateEditableMesh()
        local v = {}
        for n, p in {Vector3.new(0, 0, 0), Vector3.new(4, 0, 0), Vector3.new(4, 4, 0), Vector3.new(0, 4, 0)} do
            v[n] = mesh:AddVertex(p)
        end
        local face = mesh:AddFace(v[1], v[2], v[3], v[4])
        local uvs, normal = {}, mesh:AddNormal(Vector3.zAxis)
        for n, p in {V(0, 1), V(1, 1), V(1, 0), V(0, 0)} do uvs[n] = mesh:AddUV(p) end
        mesh:SetFaceUVs(face, uvs) mesh:SetFaceNormals(face, {normal, normal, normal, normal})
        local box = {Direction = -Vector3.zAxis, Position = Vector3.new(1, 1, 0), Size = Vector3.new(2, 2, 2), Up = Vector3.yAxis}
        local skin = new(4, 4)
        skin:DrawImageProjected(mesh, box, {Decal = new(2, 2, RED)})
        print(at(skin, 0, 3), at(skin, 1, 2), at(skin, 2, 3), at(skin, 0, 1))
        local seen = new(2, 2)
        seen:SampleImageProjected(mesh, skin, box, {})
        print(at(seen, 0, 0), at(seen, 0, 1))
        box.Direction = Vector3.zero
        print(pcall(skin.DrawImageProjected, skin, mesh, box, {Decal = skin}))",
        &[
            "255 0 0 255 255 0 0 255 0 0 0 0 0 0 0 0",
            "255 0 0 255 255 0 0 255",
            "false the Direction has no length",
        ],
    );
}

#[test]
fn what_is_wrong_is_told() {
    prints(
        "local image = new(4, 4)
        local function fails(f, ...) print(select(2, pcall(f, ...))) end
        fails(Assets.CreateEditableImage, Assets, {Size = V(1025, 4)})
        fails(Assets.CreateEditableImage, Assets, {Size = V(0, 4)})
        fails(image.ReadPixelsBuffer, image, V(1, 1), V(4, 4))
        fails(image.WritePixelsBuffer, image, V(0, 0), V(2, 2), buffer.create(15))
        fails(image.DrawRectangle, image, V(4, 0), V(1, 1), RED)
        fails(image.DrawImage, image, V(0, 0), workspace)
        fails(image.DrawCircle, image, V(0, 0), 2)
        print((pcall(function() image.Size = V(8, 8) end)), image.Size)
        image:Destroy()
        fails(image.DrawCircle, image, V(0, 0), 2, RED)
        fails(image.ReadPixelsBuffer, image, V(0, 0), V(1, 1))",
        &[
            "the Size of an EditableImage is from 1 to 1024 pixels each way",
            "the Size of an EditableImage is from 1 to 1024 pixels each way",
            "the region is not inside the image, which is 4 by 4",
            "the buffer has 15 bytes, and pixels of this size take 16",
            "the position of the rectangle is outside the image",
            "Unable to cast Instance to EditableImage",
            "Argument 3 missing or nil",
            "false 4, 4",
            "the EditableImage has been destroyed",
            "the EditableImage has been destroyed",
        ],
    );
}

#[test]
fn content_of_an_image_goes_wherever_an_image_does() {
    let world = ran("local image = new(4, 4, RED)
        local content = Content.fromObject(image)
        print(content.SourceType.Name, content.Object == image, content.Uri)
        local label = Instance.new('ImageLabel')
        label.ImageContent = content
        print(label.ImageContent.Object == image, label.Image == '')
        local decal = Instance.new('Decal')
        decal.TextureContent = content
        local part = Instance.new('MeshPart')
        part.TextureContent = content
        local beam = Instance.new('Beam')
        beam.TextureContent = content
        local look = Assets:CreateSurfaceAppearanceAsync({ColorMap = content, NormalMap = Content.fromUri('rbxassetid://5')})
        print(look.ColorMapContent.Object == image, look.NormalMapContent.Uri)
        for _, shows in {label, decal, part, beam, look} do shows.Parent = workspace end
        workspace:SetAttribute('Done', true)");
    assert_eq!(
        world.lines(),
        ["Object true nil", "true true", "true rbxassetid://5"]
    );
    // All of them name the one image that is drawn on.
    let model = world.model.borrow();
    let store = Made::of(&model);
    let id = model.instances_of("EditableImage").next().unwrap();
    for (class, property) in [
        ("ImageLabel", "ImageContent"),
        ("Decal", "TextureContent"),
        ("MeshPart", "TextureContent"),
        ("Beam", "TextureContent"),
        ("SurfaceAppearance", "ColorMapContent"),
    ] {
        let shows = model.instances_of(class).next().unwrap();
        let name = model.read(shows).content(property).unwrap();
        assert_eq!(store.editor_of(&name), Some(id), "{class}");
        assert_eq!(store.canvas(&name).unwrap().rgba()[..4], [255, 0, 0, 255]);
    }
}

#[test]
fn an_image_that_is_destroyed_is_shown_no_more() {
    let world = ran("local image = new(4, 4, RED)
        local decal = Instance.new('Decal')
        decal.TextureContent = Content.fromObject(image)
        decal.Parent = workspace
        local mesh = Assets:CreateEditableMesh()
        mesh:AddFace(mesh:AddVertex(Vector3.zero), mesh:AddVertex(Vector3.xAxis), mesh:AddVertex(Vector3.one))
        local part = Assets:CreateMeshPartAsync(Content.fromObject(mesh))
        part.Parent = workspace
        image:Destroy() mesh:Destroy()");
    let model = world.model.borrow();
    let store = Made::of(&model);
    let decal = model.instances_of("Decal").next().unwrap();
    let image = model.read(decal).content("TextureContent").unwrap();
    assert!(!store.has(&image));
    let part = model.instances_of("MeshPart").next().unwrap();
    let mesh = model.read(part).content("MeshContent").unwrap();
    let live = placewright_core::made::edited(&mesh).unwrap().live;
    // What it collides as is still there.
    assert!(!store.has(live) && store.has(&mesh));
}

#[test]
fn an_image_is_kept_as_content_and_copied() {
    prints(
        "local image = new(5, 3, RED)
        image:DrawRectangle(V(1, 1), V(1, 1), BLUE, 0.5)
        local result, content = Assets:CreateDataModelContentAsync(Content.fromObject(image))
        print(result.Name, content.SourceType.Name)
        image:DrawRectangle(V(0, 0), V(5, 3), BLUE)
        local back = Assets:CreateEditableImageAsync(content)
        print(back.Size, at(back, 0, 0), at(back, 1, 1))
        local copy = Assets:CreateEditableImageAsync(Content.fromObject(image))
        image:Destroy()
        print(at(copy, 0, 0))
        print(pcall(function() return Assets:CreateEditableImageAsync(Content.none) end))
        print((pcall(function() return Assets:CreateDataModelContentAsync(Content.fromUri('rbxassetid://1')) end)))",
        &[
            "Success Opaque",
            "5, 3 255 0 0 255 0 0 255 128",
            "0 0 255 255",
            "false test:24: the content is of no image",
            "false",
        ],
    );
}

#[test]
fn an_image_of_the_pack_is_copied_once_it_is_here() {
    let world = World::real();
    let png = |side: u32| {
        // Its left half is red and its right half blue.
        let row = [[255, 0, 0, 255], [0, 0, 255, 255]];
        let pixels = (0..side * side).flat_map(|n| row[usize::from(n % side >= side / 2)]);
        let pixels: Vec<u8> = pixels.collect();
        placewright_pack::image::encode_png(side, side, &pixels).unwrap()
    };
    world.run(&format!(
        "{SETUP}
        local image = Assets:CreateEditableImageAsync(Content.fromUri('rbxassetid://1'))
        print(image.Size, at(image, 1, 3), at(image, 2, 0))
        local large = Assets:CreateEditableImageAsync('rbxassetid://2')
        print(large.Size, at(large, 0, 0), at(large, 749, 0))
        print(pcall(function() return Assets:CreateEditableImageAsync('rbxassetid://3') end))"
    ));
    for (id, bytes) in [
        ("1", Ok(png(4))),
        ("2", Ok(png(1500))),
        ("3", Err("no such file".to_owned())),
    ] {
        world.steps(2);
        let store = Made::of(&world.model.borrow());
        let name = format!("rbxassetid://{id}");
        assert_eq!(
            store.take_wanted().into_iter().collect::<Vec<_>>(),
            [name.as_str().into()]
        );
        store.give(&name, bytes.map(Into::into));
    }
    world.steps(2);
    world.assert_no_errors();
    let lines = world.lines();
    assert_eq!(lines[0], "4, 4 255 0 0 255 0 0 255 255");
    assert_eq!(lines[1], "750, 750 255 0 0 255 0 0 255 255");
    assert!(lines[2].ends_with("the image rbxassetid://3 is not here: no such file"));
}

#[test]
fn a_decal_is_made_of_images_a_script_draws() {
    let world = ran("local image = new(4, 4, RED)
        local decal = Assets:CreateDecalAsync({TextureContent = Content.fromObject(image), Extra = 1})
        print(decal.ClassName, decal.Parent, decal.TextureContent.Object == image)
        for _, maps in {{}, {TextureContent = Content.fromUri('rbxassetid://1')}, {NormalMapContent = Content.none}} do
            print(pcall(Assets.CreateDecalAsync, Assets, maps))
        end");
    assert_eq!(
        world.lines(),
        [
            "CreateDecalAsync: Extra is not a map of a decal",
            "Decal nil true",
            "false at least one map has to be given",
            "false TextureContent has to be content of an EditableImage",
            "false NormalMapContent has to be content of an EditableImage",
        ]
    );
    assert_eq!(world.of(placewright_script::OutputLevel::Warn).len(), 1);
}

#[test]
fn layers_are_composed_into_the_maps_of_a_decal() {
    prints(
        "local below, above, rough = new(2, 2, RED), new(2, 2), new(2, 2, Color3.new(0, 0, 0))
        above:DrawRectangle(V(1, 0), V(1, 2), BLUE)
        local function of(image) return Content.fromObject(image) end
        local decal = Instance.new('Decal')
        decal.NormalMapContent = Content.fromUri('rbxassetid://1')
        local layers = {{ColorMap = of(below)}, {ColorMap = of(above), RoughnessMap = of(rough), UVOffset = V(0.5, 0)}}
        Assets:ComposeDecalAsync(decal, layers)
        print(decal.TextureContent.SourceType.Name, decal.NormalMapContent.SourceType.Name, decal.MetalnessMapContent.SourceType.Name)
        local color = Assets:CreateEditableImageAsync(decal.TextureContent)
        print(at(color, 0, 0), at(color, 1, 0))
        local made = Assets:CreateEditableImageAsync(decal.RoughnessMapContent)
        print(at(made, 0, 0), at(made, 1, 0))
        local told = Assets:GetComposedDecalLayers(decal)
        print(#told, told[1].UVScale, told[2].UVOffset, told[2].RoughnessMap.Object == rough, told[2].NormalMap)
        decal.NormalMapContent = Content.fromUri('rbxassetid://1')
        print(#Assets:GetComposedDecalLayers(decal))
        print(pcall(Assets.ComposeDecalAsync, Assets, decal, {{NormalMap = of(below)}}))
        print(pcall(Assets.ComposeDecalAsync, Assets, decal, table.create(9, {ColorMap = of(below)})))
        task.spawn(Assets.ComposeDecalAsync, Assets, decal, layers)
        print(pcall(Assets.ComposeDecalAsync, Assets, decal, layers))
        task.wait() print(pcall(Assets.ComposeDecalAsync, Assets, decal, layers))",
        &[
            "Opaque None None",
            "0 0 255 255 255 0 0 255",
            "0 0 0 255 255 255 255 255",
            "2 nil 0.5, 0 true nil",
            "0",
            "false every layer needs a ColorMap",
            "false a decal has at most 8 layers",
            "false ComposeDecalAsync is still at work on this decal",
            "true",
        ],
    );
}

#[test]
fn an_asset_of_the_platform_is_not_made_and_the_script_is_told() {
    let world = ran("local image = new(4, 4)
        local player = Instance.new('Folder')
        print(Assets:PromptCreateAssetAsync(player, image, Enum.AssetType.Image))
        print(Assets:PromptCreatePlatformContentAsync(player, image, Enum.AssetType.Image))
        print(Assets:CreateAssetAsync(image, Enum.AssetType.Image))
        print((pcall(Assets.CreatePlatformContentAsync, Assets, image, Enum.AssetType.Image)))");
    assert_eq!(
        world.lines(),
        [
            "PromptCreateAssetAsync: assets cannot be made on the platform from here",
            "Enum.PromptCreateAssetResult.UploadFailed nil",
            "PromptCreatePlatformContentAsync: assets cannot be made on the platform from here",
            "Enum.PromptCreatePlatformContentResult.UploadFailed nil",
            "CreateAssetAsync: assets cannot be made on the platform from here",
            "Enum.CreateAssetResult.UploadFailed nil",
            "false",
        ]
    );
    assert_eq!(world.of(placewright_script::OutputLevel::Warn).len(), 3);
}

/// Content that is no file of the pack is not asked for from it.
#[test]
fn made_content_that_is_gone_is_not_asked_of_the_pack() {
    let world = ran("print((pcall(function() return Assets:CreateEditableImageAsync('placewright://made/5') end)))");
    assert_eq!(world.lines(), ["false"]);
    let model = world.model.borrow();
    assert!(Made::of(&model).take_wanted().is_empty());
}
