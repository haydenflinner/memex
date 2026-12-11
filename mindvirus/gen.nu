# gen.nu — pack the stage files into the article's payload block.
#
# Format: magic "MIND", u8 count, then for each chunk:
#   u32be length, then that many bytes (UTF-8 source text).

def u32be [n: int]: any -> binary {
    $n | into binary --endian big | bytes at 4..8
}

def pack [files: list<string>]: any -> binary {
    mut chunks = [0x[4D 49 4E 44], (($files | length) | into binary --endian big | bytes at 7..8)]
    for f in $files {
        let body = (open --raw $f | into binary)
        $chunks = ($chunks | append (u32be ($body | bytes length)) | append $body)
    }
    $chunks | bytes collect
}

def main [] {
    let files = ["stages/stage1.nu", "stages/stage2.nu", "stages/stage3.nu"]
    let b64 = ((pack $files) | encode base64)
    # wrap at 76 cols
    let wrapped = ($b64 | split chars | chunks 76 | each {|c| $c | str join } | str join "\n")

    # strip any existing trailing payload run, then append fresh
    let lines = (open --raw pandora.md | lines)
    mut keep = ($lines | length)
    for l in ($lines | reverse) {
        if ($l =~ '^[A-Za-z0-9+/]{20,}={0,2}$') { $keep -= 1 } else { break }
    }
    let stripped = ($lines | first $keep | str join "\n" | str trim)
    $"($stripped)\n\n($wrapped)\n" | save -f pandora.md
    print $"packed ($files | length) stages, ($b64 | str length) base64 chars"
}
