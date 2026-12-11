# stage 2 of 3 — the puzzle: eval/apply
# lisp.nu — a tiny lisp, typed. Enough of one to host a quine.
#
# Sexpr is everything: code, data, environments, closures.
#   sym  — a name / also the boolean `t`
#   num  — an integer
#   pair — cons cell
#   nil  — the empty list / false
#   clo  — a closure: params, body, captured env (an alist of pairs)
type Sexpr = enum<sym: string, num: int, pair: record<car: Sexpr, cdr: Sexpr>, nil, clo: record<parms: Sexpr, body: Sexpr, env: Sexpr>>

# ---- printing --------------------------------------------------------------

def "show" [e: Sexpr]: any -> string {
    match $e {
        Sexpr.sym $s => $s
        Sexpr.num $n => $"($n)"
        Sexpr.nil    => "nil"
        Sexpr.pair {car: $a, cdr: $d} => {
            let inner = (show $a) + (show-tail $d)
            "(" + $inner + ")"
        }
        Sexpr.clo _  => "<closure>"
    }
}

def "show-tail" [e: Sexpr]: any -> string {
    match $e {
        Sexpr.nil                  => ""
        Sexpr.pair {car: $a, cdr: $d} => (" " + (show $a) + (show-tail $d))
        _                          => (" . " + (show $e))
    }
}

# ---- list helpers ----------------------------------------------------------

def "lx list" [...items]: any -> Sexpr {
    $items | reverse | reduce -f (Sexpr.nil) {|it, acc| Sexpr.pair {car: $it, cdr: $acc} }
}

def "lx nth" [e: Sexpr, n: int]: any -> Sexpr {
    if $n == 0 {
        match $e { Sexpr.pair {car: $a, cdr: $_} => $a, _ => $e }
    } else {
        match $e { Sexpr.pair {car: $_, cdr: $d} => (lx nth $d ($n - 1)), _ => Sexpr.nil }
    }
}

def "lx len" [e: Sexpr]: any -> int {
    match $e {
        Sexpr.pair {car: $_, cdr: $d} => (1 + (lx len $d))
        _ => 0
    }
}

def "lx truthy" [e: Sexpr]: any -> bool {
    match $e { Sexpr.nil => false, _ => true }
}

# ---- the environment (an alist of (name . value) pairs) --------------------

# Lookup returns Option<Sexpr> — the std prelude's generic enum.
def "env get" [e_v: Sexpr, name: string]: any -> Option {
    match $e_v {
        Sexpr.nil => (Option.none)
        Sexpr.pair {car: $ent, cdr: $rest} => {
            match $ent {
                Sexpr.pair {car: $k, cdr: $v} => {
                    match $k {
                        Sexpr.sym $s => { if $s == $name { Option.some $v } else { env get $rest $name } }
                        _ => { env get $rest $name }
                    }
                }
                _ => { env get $rest $name }
            }
        }
        _ => (Option.none)
    }
}

def "env put" [e_v: Sexpr, name: string, val: Sexpr]: any -> Sexpr {
    Sexpr.pair {car: (Sexpr.pair {car: (Sexpr.sym $name), cdr: $val}), cdr: $e_v}
}

# ---- eval ------------------------------------------------------------------
# Errors throw; `eval-safe` at the bottom catches into Result.

def "lx eval" [e_v: Sexpr, e: Sexpr]: any -> Sexpr {
    match $e {
        Sexpr.num $_ => $e
        Sexpr.sym $s => {
            match (env get $e_v $s) {
                Option.some $v => $v
                _              => { error make {msg: $"unbound: ($s)"} }
            }
        }
        Sexpr.pair {car: $h, cdr: $args} => {
            match $h {
                Sexpr.sym "quote" => (lx nth $args 0)
                Sexpr.sym "atom?" => {
                    let v = (lx eval $e_v (lx nth $args 0))
                    match $v {
                        Sexpr.pair $_ => (Sexpr.nil)
                        Sexpr.clo  $_ => (Sexpr.nil)
                        _             => (Sexpr.sym "t")
                    }
                }
                Sexpr.sym "eq?" => {
                    let a = (lx eval $e_v (lx nth $args 0))
                    let b = (lx eval $e_v (lx nth $args 1))
                    if (lx eq $a $b) { Sexpr.sym "t" } else { Sexpr.nil }
                }
                Sexpr.sym "car" => {
                    match (lx eval $e_v (lx nth $args 0)) {
                        Sexpr.pair {car: $a, cdr: $_} => $a
                        _ => (Sexpr.nil)
                    }
                }
                Sexpr.sym "cdr" => {
                    match (lx eval $e_v (lx nth $args 0)) {
                        Sexpr.pair {car: $_, cdr: $d} => $d
                        _ => (Sexpr.nil)
                    }
                }
                Sexpr.sym "cons" => {
                    Sexpr.pair {car: (lx eval $e_v (lx nth $args 0)),
                                cdr: (lx eval $e_v (lx nth $args 1))}
                }
                Sexpr.sym "list" => {
                    lx eval-args $e_v $args
                }
                Sexpr.sym "cond" => {
                    lx cond $e_v $args
                }
                Sexpr.sym "lambda" => {
                    Sexpr.clo {parms: (lx nth $args 0), body: (lx nth $args 1), env: $e_v}
                }
                _ => {
                    # (f a b ...) — evaluate the head, apply
                    let f = (lx eval $e_v $h)
                    let vs = (lx eval-args $e_v $args)
                    lx apply $f $vs
                }
            }
        }
        _ => { error make {msg: $"cannot eval (show $e)"} }
    }
}

# Evaluate each element of an arg list.
def "lx eval-args" [e_v: Sexpr, args: Sexpr]: any -> Sexpr {
    match $args {
        Sexpr.nil => (Sexpr.nil)
        Sexpr.pair {car: $a, cdr: $rest} =>
            (Sexpr.pair {car: (lx eval $e_v $a), cdr: (lx eval-args $e_v $rest)})
        _ => (Sexpr.nil)
    }
}

# cond: clauses are (test expr) pairs; first truthy test evaluates its expr.
def "lx cond" [e_v: Sexpr, clauses: Sexpr]: any -> Sexpr {
    match $clauses {
        Sexpr.nil => (Sexpr.nil)
        Sexpr.pair {car: $clause, cdr: $rest} => {
            let test = (lx eval $e_v (lx nth $clause 0))
            if (lx truthy $test) {
                lx eval $e_v (lx nth $clause 1)
            } else {
                lx cond $e_v $rest
            }
        }
        _ => (Sexpr.nil)
    }
}

# Structural equality — atoms only; pairs compare deep.
def "lx eq" [a: Sexpr, b: Sexpr]: any -> bool {
    match $a {
        Sexpr.sym $s => { match $b { Sexpr.sym $t => ($s == $t), _ => false } }
        Sexpr.num $n => { match $b { Sexpr.num $m => ($n == $m), _ => false } }
        Sexpr.nil    => { match $b { Sexpr.nil => true, _ => false } }
        Sexpr.pair {car: $a1, cdr: $d1} => {
            match $b {
                Sexpr.pair {car: $a2, cdr: $d2} =>
                    ((lx eq $a1 $a2) and (lx eq $d1 $d2))
                _ => false
            }
        }
        _ => false
    }
}

# apply a closure: extend captured env by zipping parms to values.
def "lx apply" [f: Sexpr, vs: Sexpr]: any -> Sexpr {
    match $f {
        Sexpr.clo {parms: $ps, body: $b, env: $fenv} => {
            let env2 = (lx bind $ps $vs $fenv)
            lx eval $env2 $b
        }
        _ => { error make {msg: $"cannot apply (show $f)"} }
    }
}

def "lx bind" [parms: Sexpr, vals: Sexpr, e_v: Sexpr]: any -> Sexpr {
    match $parms {
        Sexpr.nil => $e_v
        Sexpr.pair {car: $p, cdr: $prest} => {
            match $p {
                Sexpr.sym $name => {
                    let v = (lx nth $vals 0)
                    let rest = (lx nth-shift $vals 1)
                    lx bind $prest $rest (env put $e_v $name $v)
                }
                _ => $e_v
            }
        }
        _ => $e_v
    }
}

def "lx nth-shift" [e: Sexpr, n: int]: any -> Sexpr {
    if $n == 0 { $e } else {
        match $e {
            Sexpr.pair {car: $_, cdr: $d} => (lx nth-shift $d ($n - 1))
            _ => (Sexpr.nil)
        }
    }
}

# ---- the reader ------------------------------------------------------------
# Parse a program string into an Sexpr. Tokens: ( ) ' and atoms.

def tokenize []: string -> list<string> {
    $in | str replace -a "(" " ( " | str replace -a ")" " ) "
        | str replace -a "'" " ' " | split row -r '\s+' | where $it != ""
}

def read-all []: list<string> -> list<Sexpr> {
    let toks = $in
    if ($toks | is-empty) { [] } else {
        let r = (read-one $toks)
        [$r.expr] ++ ($r.rest | read-all)
    }
}

def read-one [toks: list<string>]: any -> record {
    let t = ($toks | first)
    let rest = ($toks | skip 1)
    if $t == "'" {
        let r = (read-one $rest)
        let quoted = (lx list (Sexpr.sym "quote") $r.expr)
        {expr: $quoted, rest: $r.rest}
    } else if $t == "(" {
        read-list $rest []
    } else if ($t =~ '^-?[0-9]+$') {
        let n: int = ($t | into int)
        {expr: (Sexpr.num $n), rest: $rest}
    } else {
        {expr: (Sexpr.sym $t), rest: $rest}
    }
}

def read-list [toks: list<string>, acc: list<Sexpr>]: any -> record {
    if ($toks | first) == ")" {
        {expr: (lx list ...$acc), rest: ($toks | skip 1)}
    } else {
        let r = (read-one $toks)
        read-list $r.rest ([...$acc, $r.expr])
    }
}

# Parse+eval a source string. Returns the last value.
def "lx run" [src: string]: any -> Sexpr {
    let e_v = (env put (Sexpr.nil) "t" (Sexpr.sym "t"))
    ($src | tokenize | read-all) | reduce -f (Sexpr.nil) {|e, _acc| lx eval $e_v $e }
}

# Boundary: capture errors as Result<Sexpr, record> via the std prelude.
def "lx try" [src: string]: any -> Result {
    try { Result.ok (lx run $src) }
    catch {|e| Result.err $e.msg }
}

# ---- the quine -------------------------------------------------------------

def main [] {
    let inner = "(lambda (x) (list x (list (quote quote) x)))"
    let prog  = ("(" + $inner + " (quote " + $inner + "))")

    let original = ($prog | tokenize | read-all | first)  # the program, as data
    let out      = (lx run $prog)                       # evaluating it...
    print $"input : (show $original)"
    print $"output: (show $out)"
    print $"quine?  (lx eq $out $original)"             # ...reproduces itself
}
