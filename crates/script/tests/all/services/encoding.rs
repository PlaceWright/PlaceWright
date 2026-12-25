//! `EncodingService`, against what Studio's own was seen to answer.

use super::world;

const PRELUDE: &str = r#"
    local E = game:GetService("EncodingService")
    local Zstd = Enum.CompressionAlgorithm.Zstd
    local from, text = buffer.fromstring, buffer.tostring
    local function hex(s) return (string.gsub(s, ".", function(c) return string.format("%02x", string.byte(c)) end)) end
    local function why(name, ...) return select(2, pcall(E[name], E, ...)) end
"#;

#[track_caller]
fn prints(source: &str, expected: &[&str]) {
    let world = world();
    world.clear();
    assert_eq!(world.printed(&format!("{PRELUDE}{source}")), expected);
}

#[test]
fn base64() {
    prints(
        r#"
        print(text(E:Base64Encode(from("hello?>~"))), buffer.len(E:Base64Encode(from(""))))
        print(text(E:Base64Decode(from("aGVsbG8/Pn4="))), buffer.len(E:Base64Decode(from(""))))
        print(why("Base64Encode", "x"))
        print(why("Base64Encode"))
        for _, bad in { "aGVsbG8_Pn4=", "a", "====", "ab=c" } do
            assert(not pcall(E.Base64Decode, E, from(bad)), bad)
        end
        "#,
        &[
            "aGVsbG8/Pn4= 0",
            "hello?>~ 0",
            "Argument 1 missing or nil",
            "Argument 1 missing or nil",
        ],
    );
}

#[test]
fn hashes() {
    prints(
        r#"
        for _, by in Enum.HashAlgorithm:GetEnumItems() do
            local hash = E:ComputeStringHash("abc", by)
            assert(hash == text(E:ComputeBufferHash(from("abc"), by)))
            print(by.Name, hex(hash))
        end
        assert(#E:ComputeStringHash("\255\0", "Md5") == 16)
        print(why("ComputeStringHash", "a", "No"))
        "#,
        &[
            "Blake2b bddd813c634239723171ef3fee98579b94964e3bb1cb3e427262c8c068d52319",
            "Blake3 6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85",
            "Md5 900150983cd24fb0d6963f7d28e17f72",
            "Sha1 a9993e364706816aba3e25717850c26c9cd0d89d",
            "Sha256 ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
            "Unable to cast string to HashAlgorithm",
        ],
    );
}

#[test]
fn compression() {
    prints(
        r#"
        local long = string.rep("placewright ", 200)
        for _, level in { -7, 0, 1, 22 } do
            local small = E:CompressBuffer(from(long), Zstd, level)
            assert(buffer.len(small) < 60)
            assert(E:GetDecompressedBufferSize(small, Zstd) == #long)
            assert(text(E:DecompressBuffer(small, Zstd)) == long)
        end
        -- What Studio made of the same text.
        local seen = "28b52ffd6060089d000060706c61636577726967687420010051b95f92"
        local bytes = string.gsub(seen, "..", function(two) return string.char(tonumber(two, 16)) end)
        assert(text(E:DecompressBuffer(from(bytes), Zstd)) == long)
        local none = E:CompressBuffer(from(""), Zstd)
        print(E:GetDecompressedBufferSize(none, Zstd), buffer.len(E:DecompressBuffer(none, Zstd)))
        print(E:GetDecompressedBufferSize(from("junk"), Zstd), E:GetDecompressedBufferSize(from(""), Zstd))
        for _, bad in { "junk", "", string.sub(bytes, 1, -4) } do
            assert(not pcall(E.DecompressBuffer, E, from(bad), Zstd))
        end
        for _, level in { -8, 23 } do
            assert(not pcall(E.CompressBuffer, E, from("x"), Zstd, level))
        end
        "#,
        &["0 0", "nil nil"],
    );
}
