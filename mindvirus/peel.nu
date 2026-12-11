# peel.nu — extract and unfold the payload embedded in a seed file.
#
#   nu peel.nu pandora.md          → writes decoded stages to decoded/
#   nu peel.nu pandora.md --run    → also runs each stage in order
#
# The payload is the trailing run of base64-looking lines at end of file.
# No markers — the file just stops being text. Decoded: magic "MIND",
# u8 count, u32be-length-prefixed chunks. Each chunk is a nushell script.

def payload-run [lines: list<string>]: any -> int {
    # index where the trailing base64 run begins (== length if none)
    mut start = ($lines | length)
    for l in ($lines | reverse) {
        if ($l =~ '^[A-Za-z0-9+/]{4,}={0,2}$') {
            $start -= 1
        } else { break }
    }
    $start
}

def extract-blob [file: path]: any -> binary {
    let lines = (open --raw $file | decode utf-8 | lines)
    let start = (payload-run $lines)
    if $start == ($lines | length) { error make {msg: "no payload block found"} }
    $lines | skip $start | str join | decode base64
}

def unpack [blob: binary]: any -> list<binary> {
    let magic = ($blob | bytes at 0..<4 | decode utf-8)
    if $magic != "MIND" { error make {msg: $"bad magic: ($magic)"} }
    let count = ($blob | bytes at 4..<5 | into int)
    mut pos = 5
    mut stages = []
    for _ in 0..<$count {
        let len = ($blob | bytes at $pos..<($pos + 4) | into int --endian big)
        $pos += 4
        $stages = ($stages | append ($blob | bytes at $pos..<($pos + $len)))
        $pos += $len
    }
    $stages
}

def main [file: path, --run, --nubin: path = "nu"] {
    let stages = (unpack (extract-blob $file))
    mkdir decoded
    $stages | enumerate | each {|s|
        let src = ($s.item | decode utf-8)
        let out = $"decoded/stage($s.index + 1).nu"
        $src | save -f $out
        let banner = ($src | lines | first)
        print $"stage ($s.index + 1): ($src | str length) B → ($out)"
        print $"        ($banner)"
    }
    print ""
    if $run {
        for i in 1..<($stages | length) {
            print $"─── stage ($i) ───"
            ^$nubin $"decoded/stage($i).nu"
            print ""
        }
        print "─── final stage ───"
        print $"to complete the circuit: ($nubin) decoded/stage($stages | length).nu ($file)"
    } else {
        print $"to run the stages: nu peel.nu ($file) --run"
    }
}
