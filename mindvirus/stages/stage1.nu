# stage 1 of 3 — substrate: a forth
# forth.nu — a tiny forth in nushell.
#
# Stack machine. Words are lists of tokens in a dictionary.
# Just enough for arithmetic, definitions, and the thing this file
# exists for: SOURCE — the word that hands you your own input buffer,
# which is all a quine needs.

# Run a token list under state {stack, dict, src}.
def "f exec" [toks: list<string>, st: record]: any -> record {
    mut stack = $st.stack
    mut dict = $st.dict
    mut i = 0
    let n = ($toks | length)
    while $i < $n {
        let t = ($toks | get $i)
        if $t == ":" {
            let name = ($toks | get ($i + 1))
            mut body = []
            mut j = ($i + 2)
            while ($toks | get $j) != ";" {
                $body = ($body | append ($toks | get $j))
                $j += 1
            }
            $dict = ($dict | insert $name $body)
            $i = $j + 1
        } else if ($t =~ '^-?[0-9]+$') {
            let v: int = ($t | into int)
            $stack = ($stack | append $v)
            $i += 1
        } else {
            let r = (f word $t $toks $i {stack: $stack, dict: $dict, src: $st.src})
            $stack = $r.stack
            $i = $r.i
        }
    }
    {stack: $stack, dict: $dict}
}

# One word. Returns {stack, i} — i is the index of the NEXT token.
def "f word" [t: string, toks: list<string>, i: int, st: record]: any -> record {
    mut stack = $st.stack
    let pop = {|s| {v: ($s | last), s: ($s | drop)} }
    if $t == "source" {
        $stack = ($stack | append $st.src)
    } else if $t == "type" {
        print -n ($stack | last)
        $stack = ($stack | drop)
    } else if $t == "emit" {
        print -n (($stack | last) | into binary | decode utf-8)
        $stack = ($stack | drop)
    } else if $t == "." {
        print ($stack | last)
        $stack = ($stack | drop)
    } else if $t == "cr" {
        print ""
    } else if $t == "dup" {
        $stack = ($stack | append ($stack | last))
    } else if $t == "drop" {
        $stack = ($stack | drop)
    } else if $t == "swap" {
        let a = ($stack | last)
        let b = ($stack | drop | last)
        $stack = ($stack | drop | drop | append $a | append $b)
    } else if $t == "over" {
        $stack = ($stack | append ($stack | drop | last))
    } else if $t in ["+", "-", "*", "/", "mod", "=", "<", ">"] {
        let b: int = ($stack | last)
        let a: int = ($stack | drop | last)
        $stack = ($stack | drop | drop)
        let v = (match $t {
            "+"   => ($a + $b)
            "-"   => ($a - $b)
            "*"   => ($a * $b)
            "/"   => ($a / $b)
            "mod" => ($a mod $b)
            "="   => (if $a == $b { -1 } else { 0 })
            "<"   => (if $a < $b { -1 } else { 0 })
            ">"   => (if $a > $b { -1 } else { 0 })
        })
        $stack = ($stack | append $v)
    } else if $t == "see" {
        # decompile: print the dictionary entry of the next word
        let name = ($toks | get ($i + 1))
        let body = ($st.dict | get $name | str join " ")
        print $": ($name) ($body) ;"
        return {stack: $stack, i: ($i + 2)}
    } else if ($t in $st.dict) {
        let r = (f exec ($st.dict | get $t) {stack: $stack, dict: $st.dict, src: $st.src})
        $stack = $r.stack
    } else {
        error make {msg: $"forth: unknown word ($t)"}
    }
    {stack: $stack, i: ($i + 1)}
}

def "f run" [src: string]: any -> nothing {
    let toks = ($src | split row -r '\s+' | where $it != "")
    f exec $toks {stack: [], dict: {}, src: $src} | ignore
}

# The program the broadcast left behind.
def main [] {
    f run ": q source type ; q"
}
