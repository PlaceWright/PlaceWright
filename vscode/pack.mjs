// Makes the extension's file from what tsc compiled: node pack.mjs <version> <file.vsix>
//
// A .vsix is a zip with the extension in a folder, and two files that say what it is. Ours
// holds no package of anybody else's, so a zip writer here takes the place of the tool that
// extensions are mostly packed with and the hundred packages which that brings.

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import zlib from "node:zlib";

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.join(here, "..");
const [version, out] = process.argv.slice(2);
if (!/^\d+\.\d+\.\d+$/.test(version ?? "") || !out) {
    throw new Error("usage: node pack.mjs <version> <file.vsix>");
}

const read = (...parts) => fs.readFileSync(path.join(...parts));
const manifest = JSON.parse(read(here, "package.json"));
manifest.version = version;
// What is only for building it.
delete manifest.devDependencies;
delete manifest.private;

const xml = (text) => text.replace(/[<>&"]/g, (letter) => `&#${letter.charCodeAt(0)};`);
const vsix = `<?xml version="1.0" encoding="utf-8"?>
<PackageManifest Version="2.0.0" xmlns="http://schemas.microsoft.com/developer/vsx-schema/2011">
  <Metadata>
    <Identity Language="en-US" Id="${manifest.name}" Version="${version}" Publisher="${manifest.publisher}"/>
    <DisplayName>${xml(manifest.displayName)}</DisplayName>
    <Description xml:space="preserve">${xml(manifest.description)}</Description>
    <Categories>${manifest.categories.join(",")}</Categories>
    <License>extension/LICENSE-MIT.txt</License>
    <Icon>extension/icon.png</Icon>
    <Properties>
      <Property Id="Microsoft.VisualStudio.Code.Engine" Value="${xml(manifest.engines.vscode)}"/>
      <Property Id="Microsoft.VisualStudio.Code.ExtensionKind" Value="${manifest.extensionKind.join(",")}"/>
      <Property Id="Microsoft.VisualStudio.Services.Links.Source" Value="${manifest.repository.url}"/>
    </Properties>
  </Metadata>
  <Installation>
    <InstallationTarget Id="Microsoft.VisualStudio.Code"/>
  </Installation>
  <Dependencies/>
  <Assets>
    <Asset Type="Microsoft.VisualStudio.Code.Manifest" Path="extension/package.json" Addressable="true"/>
    <Asset Type="Microsoft.VisualStudio.Services.Content.Details" Path="extension/README.md" Addressable="true"/>
    <Asset Type="Microsoft.VisualStudio.Services.Content.License" Path="extension/LICENSE-MIT.txt" Addressable="true"/>
    <Asset Type="Microsoft.VisualStudio.Services.Icons.Default" Path="extension/icon.png" Addressable="true"/>
  </Assets>
</PackageManifest>
`;
const types = `<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension=".json" ContentType="application/json"/><Default Extension=".vsixmanifest" ContentType="text/xml"/><Default Extension=".js" ContentType="application/javascript"/><Default Extension=".md" ContentType="text/markdown"/><Default Extension=".txt" ContentType="text/plain"/><Default Extension=".png" ContentType="image/png"/></Types>
`;

const files = [
    ["extension.vsixmanifest", Buffer.from(vsix)],
    ["[Content_Types].xml", Buffer.from(types)],
    ["extension/package.json", Buffer.from(`${JSON.stringify(manifest, null, 2)}\n`)],
    ["extension/README.md", read(here, "README.md")],
    ["extension/LICENSE-MIT.txt", read(root, "LICENSE-MIT")],
    ["extension/LICENSE-APACHE.txt", read(root, "LICENSE-APACHE")],
    ["extension/icon.png", read(root, "crates/wizard/icon/placewright.png")],
    ...fs
        .readdirSync(path.join(here, "out", "src"))
        .filter((name) => name.endsWith(".js"))
        .sort()
        .map((name) => [`extension/out/src/${name}`, read(here, "out", "src", name)]),
];

// The same files give the same bytes: each has the first time that a zip can say.
const DATE = (1 << 5) | 1;
const UTF8 = 1 << 11;
const parts = [];
const list = [];
let at = 0;
for (const [name, bytes] of files) {
    const packed = zlib.deflateRawSync(bytes, { level: 9 });
    const named = Buffer.from(name);
    // What both the file's own header and the list at the end say of it.
    const common = Buffer.alloc(26);
    common.writeUInt16LE(20, 0);
    common.writeUInt16LE(UTF8, 2);
    common.writeUInt16LE(8, 4);
    common.writeUInt16LE(DATE, 8);
    common.writeUInt32LE(zlib.crc32(bytes), 10);
    common.writeUInt32LE(packed.length, 14);
    common.writeUInt32LE(bytes.length, 18);
    common.writeUInt16LE(named.length, 22);
    const local = Buffer.concat([Buffer.from("PK\x03\x04"), common, named, packed]);
    const more = Buffer.alloc(14);
    more.writeUInt32LE(at, 10);
    list.push(Buffer.from("PK\x01\x02\x14\x00"), common, more, named);
    parts.push(local);
    at += local.length;
}
const listed = Buffer.concat(list);
const end = Buffer.alloc(22);
end.write("PK\x05\x06", 0, "latin1");
end.writeUInt16LE(files.length, 8);
end.writeUInt16LE(files.length, 10);
end.writeUInt32LE(listed.length, 12);
end.writeUInt32LE(at, 16);
fs.mkdirSync(path.dirname(path.resolve(out)), { recursive: true });
fs.writeFileSync(out, Buffer.concat([...parts, listed, end]));
console.error(`${out}: ${files.length} files`);
