# interview.nu — a typechecker for a tiny lambda calculus, in nushell.
# Types and terms as recursive enums.

use std/assert

# Ty    = tvar <name> | arrow <arg, ret> | con <name>
# Expr  = con <int> | var <name> | lam {arg, body} | app {f, x} | let {name, rhs, body}
enum Ty { tvar: string, arrow: record<arg: Ty, ret: Ty>, con: string }
enum Expr { con: int, var: string, lam: record<arg: string, body: Expr>, app: record<f: Expr, x: Expr>, let: record<name: string, rhs: Expr, body: Expr> }

# ---- pretty printing -------------------------------------------------------

def "ty show" [t: Ty]: any -> string {
    match $t {
        Ty.tvar $n   => $"t($n)"
        Ty.con $n    => $n
        Ty.arrow {arg: $a, ret: $r} =>
            (["(", (ty show $a), " → ", (ty show $r), ")"] | str join)
    }
}

def "expr show" [e: Expr]: any -> string {
    match $e {
        Expr.con $n  => $"($n)"
        Expr.var $x  => $x
        Expr.lam {arg: $x, body: $b} =>
            (["(λ", $x, " → ", (expr show $b), ")"] | str join)
        Expr.app {f: $f, x: $x} =>
            (["(", (expr show $f), " ", (expr show $x), ")"] | str join)
        Expr.let {name: $x, rhs: $r, body: $b} =>
            (["(let ", $x, " = ", (expr show $r), " in ", (expr show $b), ")"] | str join)
    }
}

# ---- substitution ----------------------------------------------------------
# A substitution is a record: tvar name -> Ty.

def "ty vars" [t: Ty]: any -> list<string> {
    match $t {
        Ty.tvar $n   => [$n]
        Ty.con $_    => []
        Ty.arrow {arg: $a, ret: $r} => ([...(ty vars $a), ...(ty vars $r)])
    }
}

def "ty subst" [s: record, t: Ty]: any -> Ty {
    match $t {
        Ty.tvar $n => { if ($n in $s) { $s | get $n } else { $t } }
        Ty.con $_  => $t
        Ty.arrow {arg: $a, ret: $r} =>
            (Ty.arrow {arg: (ty subst $s $a), ret: (ty subst $s $r)})
    }
}

# Compose: (s1 ++ s2) applies s2 first, then s1.
def "ty compose" [s1: record, s2: record]: any -> record {
    $s2 | transpose name ty
        | update ty {|r| ty subst $s1 $r.ty }
        | transpose -r | into record
        | merge $s1
}

# ---- unification -----------------------------------------------------------

def "ty unify" [a: Ty, b: Ty]: any -> record {
    match $a {
        Ty.tvar $n => { ty bind $n $b }
        Ty.con $n  => {
            match $b {
                Ty.con $m => {
                    if $n == $m { {} } else {
                        error make {msg: $"cannot unify ($n) with ($m)"}
                    }
                }
                Ty.tvar $m => { ty bind $m $a }
                _ => { error make {msg: $"cannot unify (ty show $a) with (ty show $b)"} }
            }
        }
        Ty.arrow {arg: $a1, ret: $r1} => {
            match $b {
                Ty.arrow {arg: $a2, ret: $r2} => {
                    let s1 = ty unify $a1 $a2
                    let s2 = ty unify (ty subst $s1 $r1) (ty subst $s1 $r2)
                    ty compose $s2 $s1
                }
                Ty.tvar $m => { ty bind $m $a }
                _ => { error make {msg: $"cannot unify (ty show $a) with (ty show $b)"} }
            }
        }
    }
}

# Bind tvar $n to type $t, with occurs check.
def "ty bind" [n: string, t: Ty]: any -> record {
    match $t {
        Ty.tvar $m => { if $n == $m { {} } else { {$n: $t} } }
        _ => {
            if ($n in (ty vars $t)) {
                error make {msg: $"occurs check: ($n) occurs in (ty show $t)"}
            } else {
                {$n: $t}
            }
        }
    }
}

# ---- Algorithm W -----------------------------------------------------------
# ctx: record<name -> scheme>; scheme = record<vars: list<string>, ty: Ty>
# st:  record<subs: record, supply: int>
# infer returns record<ty: Ty, subs: record, supply: int>

def "ctx vars" [ctx: record, subs: record]: any -> list<string> {
    $ctx | transpose name scheme | each {|r|
        ty vars (ty subst $subs $r.scheme.ty)
    } | flatten
}

# Replace a scheme's quantified vars with fresh tvars.
def instantiate [scheme: record, supply: int]: any -> record {
    let fresh = ($scheme.vars | enumerate | each {|r|
        {($r.item): (Ty.tvar $"s($supply + $r.index)")} })
    let s = ($fresh | reduce -f {} {|m, acc| $acc | merge $m })
    {ty: (ty subst $s $scheme.ty), supply: ($supply + ($scheme.vars | length))}
}

# Quantify vars of ty not free in ctx.
def generalize [ctx: record, subs: record, t: Ty]: any -> record {
    let free = (ctx vars $ctx $subs)
    let qvars = ((ty vars (ty subst $subs $t)) | where $it not-in $free | uniq)
    {vars: $qvars, ty: (ty subst $subs $t)}
}

def infer [ctx: record, e: Expr, st: record]: any -> record {
    match $e {
        Expr.con $_n => {
            {ty: (Ty.con "int"), subs: $st.subs, supply: $st.supply}
        }
        Expr.var $x => {
            if ($x not-in $ctx) { error make {msg: $"unbound variable ($x)"} }
            let i = (instantiate ($ctx | get $x) $st.supply)
            {ty: $i.ty, subs: $st.subs, supply: $i.supply}
        }
        Expr.lam {arg: $x, body: $b} => {
            let tv = (Ty.tvar $"s($st.supply)")
            let env2 = ($ctx | insert $x {vars: [], ty: $tv})
            let r = (infer $env2 $b {subs: $st.subs, supply: ($st.supply + 1)})
            {ty: (Ty.arrow {arg: (ty subst $r.subs $tv), ret: $r.ty}),
             subs: $r.subs, supply: $r.supply}
        }
        Expr.app {f: $f, x: $x} => {
            let rf = (infer $ctx $f $st)
            let rx = (infer $ctx $x {subs: $rf.subs, supply: $rf.supply})
            let ret = (Ty.tvar $"s($rx.supply)")
            let s = (ty unify (ty subst $rx.subs $rf.ty)
                              (Ty.arrow {arg: $rx.ty, ret: $ret}))
            let subs = (ty compose $s $rx.subs)
            {ty: (ty subst $subs $ret), subs: $subs, supply: ($rx.supply + 1)}
        }
        Expr.let {name: $x, rhs: $r0, body: $b} => {
            let r1 = (infer $ctx $r0 $st)
            let scheme = (generalize $ctx $r1.subs $r1.ty)
            let env2 = ($ctx | insert $x $scheme)
            infer $env2 $b {subs: $r1.subs, supply: $r1.supply}
        }
    }
}

# Public entry: infer the type of a closed expression.
def typeof [e: Expr]: any -> Ty {
    let r = (infer {} $e {subs: {}, supply: 0})
    ty subst $r.subs $r.ty
}

# ---- the interview ---------------------------------------------------------

def main [] {
    # succ = λn -> n + 1   (we fake primitives: `con` is int, and we
    # give `plus` a builtin scheme int -> int -> int)
    let plus = {vars: [], ty: (Ty.arrow {arg: (Ty.con "int"),
            ret: (Ty.arrow {arg: (Ty.con "int"), ret: (Ty.con "int")})})}

    # id = λx -> x
    let id = (Expr.lam {arg: "x", body: (Expr.var "x")})

    # compose = λf -> λg -> λx -> f (g x)
    let compose = (Expr.lam {arg: "f", body:
        (Expr.lam {arg: "g", body:
            (Expr.lam {arg: "x", body:
                (Expr.app {f: (Expr.var "f"),
                           x: (Expr.app {f: (Expr.var "g"), x: (Expr.var "x")})})})})})

    # let id = λx -> x in (id succ) 2    — needs let-polymorphism? not quite;
    # but `id` applied at int->int works anyway
    let prog = (Expr.let {name: "id", rhs: $id, body:
        (Expr.app {f: (Expr.app {f: (Expr.var "id"), x: (Expr.var "succ")}),
                   x: (Expr.con 2)})})

    # λx -> x x   — the occurs check bites
    let loop = (Expr.lam {arg: "x", body:
        (Expr.app {f: (Expr.var "x"), x: (Expr.var "x")})})

    let ctx = {succ: (generalize {} {} (Ty.arrow {arg: (Ty.con "int"), ret: (Ty.con "int")})),
               plus: $plus}

    # ctx-scoped typeof
    def "infer-ctx" [e: Expr]: any -> string {
        try {
            let r = (infer $ctx $e {subs: {}, supply: 0})
            ty show (ty subst $r.subs $r.ty)
        } catch {|e|
            $"!! ($e.msg)"
        }
    }

    print $"id:      (infer-ctx $id)"
    print $"compose: (infer-ctx $compose)"
    print $"prog:    (infer-ctx $prog)"
    print $"loop:    (infer-ctx $loop)"

    # let id = λx->x in (id (λy->y)) — polymorphic use of id
    let poly = (Expr.let {name: "id", rhs: $id, body:
        (Expr.app {f: (Expr.var "id"), x: $id})})
    print $"poly:    (infer-ctx $poly)"
}
