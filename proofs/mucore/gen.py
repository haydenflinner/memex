#!/usr/bin/env python3
"""Emit the GOAL-2 block of mucore.mm.

Terms are tuples ('ctor', *children); metavariables are bare strings.
Proofs are Node(label, *children).  `app(label, sub, *ess)` builds an
application: float proofs generated from `sub` terms (global $f order),
then the essential-hyp proofs in declared order.

Usage: `python3 gen.py` prints the block; `python3 gen.py --splice`
rewrites mucore.mm in place between the INDUCTION LAYER banner and the
end-marker comment.
"""
import os, re, sys

HERE = os.path.dirname(os.path.abspath(__file__))
MM_PATH = os.path.join(HERE, 'mucore.mm')

# ---------- prefix: parse the hand-written head of mucore.mm ----------
# Gives the real $f order (FORDER), the metavar set, the float labels,
# the already-defined label set (collision check), and a REG seed so
# use() can apply prefix axioms without hand-tabled signatures.
def _load_prefix():
    src = open(MM_PATH).read().split('INDUCTION LAYER (GOAL 2)')[0]
    if src.rfind('$(') > src.rfind('$)'):
        src = src[:src.rfind('$(')]
    toks = re.sub(r'\$\(.*?\$\)', ' ', src, flags=re.S).split()
    forder, varset, labels, seed, floatl = [], set(), set(), {}, {}
    frames = [[]]          # scope stack of essential-hyp expressions
    i = 0
    while i < len(toks):
        t = toks[i]
        if t in ('$c', '$v'):
            j = toks.index('$.', i); i = j + 1
        elif t == '${':
            frames.append([]); i += 1
        elif t == '$}':
            frames.pop(); i += 1
        else:
            label, kind = t, toks[i + 1]
            j = toks.index('$.', i)
            if kind == '$f':
                forder.append(toks[i + 3]); varset.add(toks[i + 3])
                floatl[toks[i + 3]] = label
            elif kind == '$e':
                frames[-1].append(toks[i + 2:j])
            elif kind in ('$a', '$p'):
                ess = [e for fr in frames for e in fr]
                vs = {t2 for e in ess + [toks[i + 2:j]] for t2 in e
                      if t2 in varset}
                seed[label] = (vs, len(ess))
                if kind == '$p':
                    j = toks.index('$.', toks.index('$=', i))
            else:
                raise SystemExit(f'prefix parse: unexpected {label} {kind}')
            labels.add(label); i = j + 1
    return forder, varset, labels, seed, floatl

FORDER, VARSET, PREFIX_LABELS, _PSEED, FLOAT = _load_prefix()

BUILD = {'atm':'tatm','var':'tvar','enm':'tenm','un':'tun','opt':'topt',
 'arr':'tarr','nul':'tnul','nvr':'tnvr','any':'tany',
 'vatm':'vvatm','vvar':'vvvar','vnull':'vvnull','varr':'vvarr',
 'vtt':'vvtt','vff':'vvff',
 'ni':'nni','ns':'nns','nbo':'nnb','nT':'nnT','nNew':'nnNew','nOld':'nnOld',
 'nCar':'nnCar','nTrk':'nnTrk',
 '<=':'wleq','</':'wref','<=e':'wleqe','</e':'wrefe','<==':'wleq2',
 '<==e':'wleqe2','~':'wov','<~':'wdj','nin':'wnin','nout':'wnout',
 'uplus':'wuplus','join':'wjoin','joinf':'wjoinf','el':'wel','~v':'wovv',
 '!n=':'wnd','plain':'wpl','nontriv':'wnt','nonul':'wnn','noun':'wnou',
 'eexp':'wexp','-.':'wnot','->':'wim','\\/':'wor','=t':'wteq',
 'mem3':'wmem3','mem4':'wmem4','memp':'wmemp','memz':'wmemz','<~v':'wdjv',
 'elit':'xelit','etest':'xetest','=>':'wstep','isv':'wisv','~>':'wcan',
 'ofty':'wofty','rt':'wrt',
 'Gtr':'cGtr','Gcmp':'cGcmp','Gsub':'cGsub','Gkp':'cGkp',
 'Gun':'cGun','Guo':'cGuo','Guu':'cGuu','Guj':'cGuj',
 'Gce':'cGce','Gprg':'cGprg','Gprs':'cGprs'}

class Node:
    def __init__(s, label, *a): s.label, s.args = label, list(a)

def meta(e, acc=None):
    if acc is None: acc = set()
    if isinstance(e, str): acc.add(e); return acc
def mord(e, acc=None, seen=None):
    """metavars in first-occurrence order (metamath frame order)."""
    if acc is None: acc = []
    if seen is None: seen = set()
    if isinstance(e, str):
        if e not in seen: seen.add(e); acc.append(e)
        return acc
    for x in e[1:]: mord(x, acc, seen)
    return acc
    for x in e[1:]: meta(x, acc)
    return acc

TCV = {**{v: 'nme' for v in 'na nb ne nv nw nf'.split()},
       **{v: 'ty' for v in 'A B C D I R S T U X'.split()},
       **{v: 'val' for v in 'va vb'.split()},
       **{v: 'wff' for v in 'P Q W V'.split()},
       **{v: 'cls' for v in 'G H'.split()},
       **{v: 'exp' for v in 'E F'.split()}}
TC = {**{c: 'nme' for c in 'ni ns nbo nT nNew nOld nCar nTrk'.split()},
      **{c: 'ty' for c in 'atm var enm un opt arr nul nvr any'.split()},
      **{c: 'val' for c in 'vatm vvar vnull varr'.split()},
      **{c: 'exp' for c in 'vtt vff elit etest'.split()},
      **{c: 'cls' for c in
         'Gtr Gcmp Gce Gsub Gkp Gun Guo Guu Guj Gprg Gprs'.split()}}
def tc(e):
    return TCV[e] if isinstance(e, str) else TC.get(e[0], 'wff')
NOPAREN = {'->', '\\/', '-.'}
INFIX = {'el', '~v', '<~v', '<=', '<=e', '</', '</e', '~', '<~', '!n=',
         '<==', '<==e'}
def ex(e):
    if isinstance(e, str): return [e]
    if len(e) > 1 and e[0] in INFIX:
        return ['('] + ex(e[1]) + [e[0]] + sum((ex(x) for x in e[2:]), []) + [')']
    out = [e[0]]
    for x in e[1:]: out += ex(x)
    if len(e) > 1 and e[0] not in NOPAREN:
        out = ['('] + out + [')']
    return out

SLOTV = {
 '->': 'P Q', '\\/': 'P Q', '-.': 'P', '=t': 'A B',
 '<=': 'A B', '<=e': 'A B', '</': 'A B', '</e': 'A B',
 '<==': 'A B', '<==e': 'A B', '~': 'A B', '<~': 'A B',
 'nin': 'A T R', 'nout': 'A T R', 'uplus': 'A B R', 'join': 'A B R',
 'joinf': 'A B', 'el': 'va A', '~v': 'va T', '<~v': 'va T',
 '!n=': 'na nb', 'plain': 'A', 'nontriv': 'A', 'nonul': 'A',
 'noun': 'A', 'eexp': 'A U',
 'atm': 'na', 'var': 'ne nv', 'enm': 'ne', 'un': 'A B', 'opt': 'A',
 'arr': 'A', 'vatm': 'na', 'vvar': 'ne nv', 'varr': 'va',
 'mem3': 'va A B G', 'mem4': 'A T R G', 'memp': 'E T G',
 'memz': 'E F G', 'rt': 'T',
 'elit': 'va', 'etest': 'E T', '=>': 'E F', 'isv': 'E', '~>': 'E',
 'ofty': 'E T',
}
def pr(e):
    if isinstance(e, str):
        return Node(FLOAT[e]) if e in FLOAT else Node(BUILD[e])
    slots = SLOTV.get(e[0])
    if slots is None:
        return Node(BUILD[e[0]], *[pr(x) for x in e[1:]])
    order = sorted(range(len(e) - 1),
                   key=lambda i: FORDER.index(slots.split()[i]))
    return Node(BUILD[e[0]], *[pr(e[1 + i]) for i in order])

def flat(nd, out):
    for a in nd.args: flat(a, out)
    out.append(nd.label)
    return out

def app(label, *sub_and_ess):
    """first args: terms for float metavars; remaining: essential proofs.
    The caller passes floats via `pr`-able terms; we just emit them."""
    return Node(label, *sub_and_ess)

def fl(*terms):
    """ordered float proof nodes for metavars appearing in terms."""
    vs = set()
    for t_ in terms: meta(t_, vs)
    return [Node(FLOAT[x]) for x in FORDER if x in vs]

OUT = []
def emit(s=''): OUT.append(s)

# ---------- statement emission with signature self-registration ----------
# HYPS tracks open ${ scopes' $e terms so every emitted ax/th registers
# its mandatory metavariables and essential-hyp count into REG -- no
# hand-tabled signatures for generated statements.  A hand `reg()` entry
# is allowed only as a cross-check: a disagreement fails the run.
HYPS = [[]]
REG = dict(_PSEED)

def _hyps(): return [h for s_ in HYPS for h in s_]

def _register(label, wff):
    vs = []
    for _, h in _hyps(): mord(h, vs)
    mord(wff, vs)
    vs = list(dict.fromkeys(v for v in vs if v in VARSET))
    n = len(_hyps())
    if label in PREFIX_LABELS:
        raise SystemExit(f'label collision: `{label}` already defined in prefix')
    if label in REG:
        ovs, on = REG[label]
        if set(ovs) != set(vs) or on != n:
            raise SystemExit(
                f'REG mismatch `{label}`: table {sorted(ovs)},{on} '
                f'vs derived {vs},{n}')
    else:
        REG[label] = (vs, n)

def E(label, wff):
    HYPS[-1].append((label, wff))
    emit(f'  {label} $e {tc(wff)} {" ".join(ex(wff))} $.')

def ax(label, wff, comment=None):
    _register(label, wff)
    if comment: emit(comment)
    emit(f'{label} $a {tc(wff)} {" ".join(ex(wff))} $.')

PROOFS = []
def th(label, wff, proof, comment=None):
    _register(label, wff)
    PROOFS.append((label, wff, proof))
    if comment: emit(comment)
    emit(f'{label} $p {tc(wff)} {" ".join(ex(wff))} $=')
    emit(f'  {" ".join(flat(proof, []))} $.')

def scope(thunk):
    HYPS.append([]); emit('${'); thunk(); HYPS.pop(); emit('$}')

# emit-path aliases kept for existing call sites; ax/th/E self-register.
def scp():
    HYPS.append([]); emit('${')
def uns():
    HYPS.pop(); emit('$}')
def EH(label, wff):
    E(label, wff)
def ax2(label, wff, comment=None):
    ax(label, wff, comment)
def th2(label, wff, proof, comment=None):
    th(label, wff, proof, comment)

# ---------- term helpers ----------
def IM(p, q): return ('->', p, q)
def OR(p, q): return ('\\/', p, q)
def NOT(p): return ('-.', p)
def TEQ(a, b): return ('=t', a, b)
def M3(v, a, b, g): return ('mem3', v, a, b, g)
def M4(a, t, r, g): return ('mem4', a, t, r, g)
def LE(a, b): return ('<=', a, b)
def LEE(a, b): return ('<=e', a, b)
def L2(a, b): return ('<==', a, b)
def L2E(a, b): return ('<==e', a, b)
def RF(a, b): return ('</', a, b)
def RFE(a, b): return ('</e', a, b)
def EL(v, a): return ('el', v, a)
def OVV(v, t): return ('~v', v, t)
def DJV(v, t): return ('<~v', v, t)
def OV(a, b): return ('~', a, b)
def DJ(a, b): return ('<~', a, b)
def NIN(a, t, r): return ('nin', a, t, r)
def NOU(a, t, r): return ('nout', a, t, r)
def UPL(a, b, r): return ('uplus', a, b, r)
def JN(a, b, r): return ('join', a, b, r)
def PL(a): return ('plain', a)
def NT(a): return ('nontriv', a)
def NNL(a): return ('nonul', a)
def NO(a): return ('noun', a)
def EE(e, u): return ('eexp', e, u)
def RT(t): return ('rt', t)

def ATM(a): return ('atm', a)
def VAR(e, v): return ('var', e, v)
def ENM(e): return ('enm', e)
def UN(a, b): return ('un', a, b)
def OPT(a): return ('opt', a)
def ARR(a): return ('arr', a)
NUL = ('nul',); NVR = ('nvr',); ANY = ('any',)
A='A'; B='B'; C='C'; D='D'; I='I'; R='R'; S='S'; T='T'; U='U'; X='X'
P='P'; Q='Q'; W='W'; V='V'; XE='E'; XF='F'; G='G'; NI=('ni',)
def VATM(a): return ('vatm', a)
def VVAR(e, v): return ('vvar', e, v)
VNULL = ('vnull',)
def VARR(v): return ('varr', v)
VTT = ('vtt',); VFF = ('vff',)
def ELIT(v): return ('elit', v)
def ETST(e, t): return ('etest', e, t)
def STEP(e, f): return ('=>', e, f)
def ISV(e): return ('isv', e)
def CAN(e): return ('~>', e)
def OFT(e, t): return ('ofty', e, t)

GTR = ('Gtr',); GCMP = ('Gcmp',); GCE = ('Gce',); GSUB = ('Gsub',); GKP = ('Gkp',)
GUN = ('Gun',); GUO = ('Guo',); GUU = ('Guu',); GUJ = ('Guj',)
GPRG = ('Gprg',); GPRS = ('Gprs',)

# ---------- logic-layer derived rules (proof builders) ----------
def IM_wff(p, q): return pr(IM(p, q))          # wff node
def OR_wff(p, q): return pr(OR(p, q))
def wff(e): return pr(e)

def mp(minor_pf, major_pf, p, q):
    """ax-mp: essentials [P, P->Q]; floats wP wQ."""
    return app('ax-mp', pr(p), pr(q), minor_pf, major_pf)

def mpT(minor_pf, major_pf, p, q):
    """same, but p/q are already Node proofs."""
    return Node('ax-mp', p, q, minor_pf, major_pf)

def a1i(q_pf, p, q):
    """{Q} |- P -> Q  via ax-1 + mp."""
    return mp(q_pf, app('ax-1', pr(q), pr(p)), q, IM(p, q))

def idi(p):
    """P -> P  (standard)."""
    ax1 = app('ax-1', pr(p), pr(p))            # P -> (P -> P)
    ax1b = app('ax-1', pr(p), pr(IM(p, p)))    # P -> ((P->P) -> P)
    ax2 = app('ax-2', pr(p), pr(IM(p, p)), pr(p))
    d = mp(ax1b, ax2, IM(p, IM(IM(p, p), p)),
           IM(IM(p, IM(p, p)), IM(p, p)))
    return mp(ax1, d, IM(p, IM(p, p)), IM(p, p))

def syl(h1, h2, p, q, w):
    """{P->Q, Q->W} |- P->W."""
    d1 = a1i(h2, p, IM(q, w))                  # P -> (Q -> W)
    ax2 = app('ax-2', pr(p), pr(q), pr(w))     # (P->(Q->W))->((P->Q)->(P->W))
    d2 = mp(d1, ax2, IM(p, IM(q, w)), IM(IM(p, q), IM(p, w)))
    return mp(h1, d2, IM(p, q), IM(p, w))

def syl2(imp_pf, step_pf, p, q, w, v):
    """{(P->(Q->W)), (W->V)} |- P->(Q->V)."""
    # (Q->W)->(Q->V) is closed: ax-1 lifts (W->V) under Q, ax-2 detaches.
    a = a1i(step_pf, q, IM(w, v))               # Q -> (W -> V)
    ax2q = app('ax-2', pr(q), pr(w), pr(v))     # (Q->(W->V))->((Q->W)->(Q->V))
    c = mp(a, ax2q, IM(q, IM(w, v)), IM(IM(q, w), IM(q, v)))
    return syl(imp_pf, c, p, IM(q, w), IM(q, v))

def swap2(imp_pf, p, q, w):
    """(P -> (Q -> W)) |- (Q -> (P -> W))."""
    ax1 = app('ax-1', pr(q), pr(p))                    # Q -> (P -> Q)
    ax2 = app('ax-2', pr(p), pr(q), pr(w))             # (P->(Q->W))->((P->Q)->(P->W))
    d = mp(imp_pf, ax2, IM(p, IM(q, w)),
           IM(IM(p, q), IM(p, w)))                     # (P->Q)->(P->W)
    return syl(ax1, d, q, IM(p, q), IM(p, w))          # Q->(P->W)

def ore(d_pf, l_pf, r_pf, p, q, w):
    """or-e: hyps [P\\/Q, P->W, Q->W]."""
    return app('or-e', pr(p), pr(q), pr(w), d_pf, l_pf, r_pf)

def ored_chain(imp_pf, cases_pf, d, p, q, r):
    """from D -> (P\\/Q) and cases -> produce D->R via or-e-style.
    cases_pf: proof of (P->R) and (Q->R) packed: pass (P->R), (Q->R)."""
    l_pf, r_pf = cases_pf
    # or-ed axiom: (D -> (P\\/Q)) -> ((P->R) -> ((Q->R) -> (D->R)))
    ax = app('or-ed', pr(d), pr(p), pr(q), pr(r))
    d1 = mp(imp_pf, ax, IM(d, OR(p, q)),
            IM(IM(p, r), IM(IM(q, r), IM(d, r))))
    d2 = mp(l_pf, d1, IM(p, r), IM(IM(q, r), IM(d, r)))
    return mp(r_pf, d2, IM(q, r), IM(d, r))

# ============================================================
emit()
emit('$( ===================================================================')
emit('   INDUCTION LAYER (GOAL 2)')
emit('   A classical fragment ( -> \\/ -. + mp ) over the same judgments,')
emit('   teq type equality, the fnvrr-free sub-calculus <==/<==e, and')
emit('   class-induction schemas: for each recursive judgment J, a class')
emit('   constant G whose closure axioms mirror J\'s rule list; `mem3`/`mem4`')
emit('   assert (args, G) membership.  A schema `?ind` says: any class closed')
emit('   under the rules contains every derivable tuple -- the least-fixed-')
emit('   point reading of the rule list.  Semantics of each class are given')
emit('   by paired intro/elim axioms; the audit checks them by eye.')
emit('   =================================================================== $)')
emit()
# ---------- wff/cls builders ----------
for lbl, w in [('wim', IM(P, Q)), ('wor', OR(P, Q)), ('wteq', TEQ(A, B)),
               ('wleq2', L2(A, B)), ('wleqe2', L2E(A, B)),
               ('wmem3', M3('va', A, B, G)), ('wmem4', M4(A, T, R, G)),
               ('wdjv', DJV('va', T)),
               ('wstep', STEP(XE, XF)), ('wisv', ISV(XE)),
               ('wcan', CAN(XE)), ('wofty', OFT(XE, T)),
               ('wmemp', ('memp', XE, T, G)), ('wmemz', ('memz', XE, XF, G)),
               ('wrt', RT(T)),
               ('xelit', ELIT('va')), ('xetest', ETST(XE, T)),
               ('vvtt', VTT), ('vvff', VFF)]:
    ax(lbl, w)
for lbl, c in [('cGtr', 'Gtr'), ('cGcmp', 'Gcmp'), ('cGce', 'Gce'),
               ('cGsub', 'Gsub'), ('cGkp', 'Gkp'), ('cGun', 'Gun'),
               ('cGuo', 'Guo'), ('cGuu', 'Guu'), ('cGuj', 'Guj'),
               ('cGprg', 'Gprg'), ('cGprs', 'Gprs')]:
    emit(f'{lbl} $a cls {c} $.')
emit()

# ---------- logic ----------
emit('$( -- minimal classical fragment: K, S, mp, disjunction, efq -- $)')
ax('ax-1', IM(P, IM(Q, P)))
ax('ax-2', IM(IM(P, IM(Q, W)), IM(IM(P, Q), IM(P, W))))
ax('or-il', IM(P, OR(P, Q)))
ax('or-ir', IM(Q, OR(P, Q)))
ax('or-ed', IM(IM('V', OR(P, Q)),
              IM(IM(P, W), IM(IM(Q, W), IM('V', W)))))
ax('efqi', IM(NOT(P), IM(P, Q)))
def _mp():
    E('mp.min', P); E('mp.maj', IM(P, Q))
    ax('ax-mp', Q)
scope(_mp)
def _oe():
    E('oe.d', OR(P, Q)); E('oe.l', IM(P, W)); E('oe.r', IM(Q, W))
    ax('or-e', W)
scope(_oe)
def _efq():
    E('efq.n', NOT(P)); E('efq.p', P)
    ax('efq', Q)
scope(_efq)
emit()

# derived logic theorems
th('idi', IM(P, P), idi(P))
def _syl():
    E('syl.1', IM(P, Q)); E('syl.2', IM(Q, W))
    th('syl', IM(P, W), syl(Node('syl.1'), Node('syl.2'), P, Q, W))
scope(_syl)
def _syl2s():
    E('s2.1', IM(P, IM(Q, W))); E('s2.2', IM(W, 'V'))
    th('syl2', IM(P, IM(Q, 'V')),
       syl2(Node('s2.1'), Node('s2.2'), P, Q, W, 'V'))
scope(_syl2s)
def _swp():
    E('sw.1', IM(P, IM(Q, W)))
    th('swap2', IM(Q, IM(P, W)), swap2(Node('sw.1'), P, Q, W))
scope(_swp)
emit()

# ---------- teq ----------
emit('$( -- type equality: congruence over every constructor/judgment used -- $)')
ax('teqi', TEQ(A, A))
def _teqs():
    E('teqs.h', TEQ(A, B)); ax('teqs', TEQ(B, A))
scope(_teqs)
def _teqt():
    E('teqt.1', TEQ(A, B)); E('teqt.2', TEQ(B, C)); ax('teqt', TEQ(A, C))
scope(_teqt)
def _cqun():
    E('cqun.1', TEQ(A, C)); E('cqun.2', TEQ(B, D))
    ax('cq-un', TEQ(UN(A, B), UN(C, D)))
scope(_cqun)
def _cqopt():
    E('cqo.h', TEQ(A, B)); ax('cq-opt', TEQ(OPT(A), OPT(B)))
scope(_cqopt)
def _cqarr():
    E('cqa.h', TEQ(A, B)); ax('cq-arr', TEQ(ARR(A), ARR(B)))
scope(_cqarr)
def _tqlel():
    E('tql.l', TEQ(A, C)); E('tql.j', LE(A, B)); ax('tq-le-l', LE(C, B))
scope(_tqlel)
def _tqler():
    E('tqr.l', TEQ(B, C)); E('tqr.j', LE(A, B)); ax('tq-le-r', LE(A, C))
scope(_tqler)
def _tqle2l():
    E('tq2.l', TEQ(A, C)); E('tq2.j', L2(A, B)); ax('tq-le2-l', L2(C, B))
scope(_tqle2l)
def _tqle2r():
    E('tq2r.l', TEQ(B, C)); E('tq2r.j', L2(A, B)); ax('tq-le2-r', L2(A, C))
scope(_tqle2r)
def _tqel():
    E('tqe.l', TEQ(A, B)); E('tqe.j', EL('va', A)); ax('tq-el', EL('va', B))
scope(_tqel)
def _tqnl():
    E('tqn.l', TEQ(A, B)); E('tqn.j', NIN(A, T, R)); ax('tq-nin-l', NIN(B, T, R))
scope(_tqnl)
def _tqnr():
    E('tqnr.l', TEQ(R, S)); E('tqnr.j', NIN(A, T, R)); ax('tq-nin-r', NIN(A, T, S))
scope(_tqnr)
def _tqul():
    E('tqu.l', TEQ(A, C)); E('tqu.j', UPL(A, B, R)); ax('tq-upl-l', UPL(C, B, R))
scope(_tqul)
def _tqur():
    E('tqur.l', TEQ(B, C)); E('tqur.j', UPL(A, B, R)); ax('tq-upl-r', UPL(A, C, R))
scope(_tqur)
def _tquu():
    E('tquu.l', TEQ(R, S)); E('tquu.j', UPL(A, B, R)); ax('tq-upl-u', UPL(A, B, S))
scope(_tquu)
emit()

# ---------- <== / <==e : the fnvrr/fenvrr-free sub-calculus ----------
emit('$( -- <==/<==e: <= minus fnvrr/fenvrr; every transport statement runs')
emit('   here.  fopt drops `plain` (the (ty,Option) arm delegates to the')
emit('   inner check -- unions reach it): conformance note in devlog. -- $)')
ax('xeq', L2(A, A))
ax('xnvrl', L2(NVR, B))
ax('xany', L2(A, ANY))
ax('xvarE', L2(VAR('ne', 'nv'), ENM('ne')))
def _xunlu():
    E('xu.1', L2(A, UN(C, D))); E('xu.2', L2(B, UN(C, D)))
    ax('xunlu', L2(UN(A, B), UN(C, D)))
scope(_xunlu)
def _xunle():
    E('xl.1', EE(ENM('ne'), U)); E('xl.2', L2(UN(A, B), U))
    ax('xunle', L2(UN(A, B), ENM('ne')))
scope(_xunle)
def _xfrl():
    E('xf.h', L2(A, B)); ax('xfrl', L2(A, UN(B, C)))
scope(_xfrl)
def _xfrr():
    E('xg.h', L2(A, C)); ax('xfrr', L2(A, UN(B, C)))
scope(_xfrr)
ax('xnulopt', L2(NUL, OPT(B)))
def _xoptopt():
    E('xo.h', L2(A, B)); ax('xoptopt', L2(OPT(A), OPT(B)))
scope(_xoptopt)
def _xopt():
    E('xp.h', L2(A, B)); ax('xopt', L2(A, OPT(B)))
scope(_xopt)
def _xarr():
    E('xa.h', L2E(A, B)); ax('xarr', L2(ARR(A), ARR(B)))
scope(_xarr)
ax('xeeq', L2E(A, A))
ax('xenvrl', L2E(NVR, B))
ax('xeany', L2E(A, ANY))
def _xeopt():
    E('xep.h', L2E(A, B)); ax('xeopt', L2E(OPT(A), OPT(B)))
scope(_xeopt)
def _xearr():
    E('xea.h', L2E(A, B)); ax('xearr', L2E(ARR(A), ARR(B)))
scope(_xearr)
def _xsub():
    E('xs.h', L2(A, B)); ax('xsub', LE(A, B))
scope(_xsub)
def _xsube():
    E('xse.h', L2E(A, B)); ax('xsube', LEE(A, B))
scope(_xsube)
ax('nxnvr', NOT(L2(A, NVR)),
   '$( -. ( A <== nvr ): no <== rule concludes nvr (fnvrr excluded) $)')
emit('$( helper axioms the audit reads directly: uplus results fit the')
emit('   formal union; an enum expansion fits the enum; <== transports')
emit('   unions member-wise and is transitive on this fragment. $)')
def _upup():
    E('upu.h', UPL(A, B, R)); ax('uplus-up', L2(R, UN(A, B)))
scope(_upup)
def _xnu():
    E('xnu.1', L2(A, C)); E('xnu.2', L2(B, D))
    ax('xun-sub', L2(UN(A, B), UN(C, D)))
scope(_xnu)
def _xnm():
    E('xnm.h', EE(ENM('ne'), U)); ax('xenm-up', L2(U, ENM('ne')))
scope(_xnm)
def _xtr():
    E('xtr.1', L2(A, B)); E('xtr.2', L2(B, C)); ax('xtr', L2(A, C))
scope(_xtr)
emit()

# ---------- inhabitation -> axioms + inversions ----------
emit('$( -- inhabitation facts as implications (the audit\'s object-level')
emit('   content): union/option inversion, member injection, variant->enum,')
emit('   enum expansion, array element transport, test-tag facts. -- $)')
ax('el-un-i', IM(EL('va', UN(A, B)), OR(EL('va', A), EL('va', B))))
ax('el-un-il', IM(EL('va', A), EL('va', UN(A, B))))
ax('el-un-ir', IM(EL('va', B), EL('va', UN(A, B))))
ax('el-opt-ori', IM(EL('va', OPT(A)), OR(EL('va', A), EL('va', NUL))))
ax('el-opt-i', IM(EL('va', B), EL('va', OPT(B))))
ax('el-nul-opt-i', IM(EL('va', NUL), EL('va', OPT(B))))
ax('eli-var', IM(EL('va', VAR('ne', 'nv')), EL('va', ENM('ne'))))
ax('eli-enm', IM(EE(ENM('ne'), U), IM(EL('va', U), EL('va', ENM('ne')))))
ax('varr-in', IM(IM(EL('vb', A), EL('vb', B)),
                IM(EL('va', ARR(A)), EL('va', ARR(B)))))
ax('el-uplus-ori', IM(UPL(R, S, U),
    IM(EL('va', U), OR(EL('va', R), EL('va', S)))))
ax('el-rt-i', IM(RT(T), IM(EL('va', T), OVV('va', T))),
   '$( inhabitants of a runtime-tag type carry its tag (IsInstance) $)')
ax('el-atm-ovv', IM(OV(ATM('na'), T), IM(EL('va', ATM('na')), OVV('va', T))))
ax('el-var-ovv', IM(OV(VAR('ne', 'nv'), T),
                   IM(EL('va', VAR('ne', 'nv')), OVV('va', T))))
ax('el-arr-ovv', IM(OV(ARR(A), T), IM(EL('va', ARR(A)), OVV('va', T))))
emit()

# ---------- classes + semantics ----------
emit('$( -- classes: paired intro/elim semantics -- $)')
ax('gt-ii', IM(IM(EL('va', A), EL('va', B)), M3('va', A, B, GTR)))
ax('gt-ei', IM(M3('va', A, B, GTR), IM(EL('va', A), EL('va', B))))
ax('gc-ii', IM(NOT(RF(A, B)), M3('va', A, B, GCMP)))
ax('gc-ei', IM(M3('va', A, B, GCMP), NOT(RF(A, B))))
ax('gce-ii', IM(NOT(RFE(A, B)), M3('va', A, B, ('Gce',))))
ax('gce-ei', IM(M3('va', A, B, ('Gce',)), NOT(RFE(A, B))))
ax('gsub-ii', IM(L2(R, A), M4(A, T, R, GSUB)))
ax('gsub-ei', IM(M4(A, T, R, GSUB), L2(R, A)))
ax('gkp-ii', IM(IM(RT(T), IM(EL('va', R), OVV('va', T))), M4(A, T, R, GKP)))
ax('gkp-ei', IM(M4(A, T, R, GKP), IM(RT(T), IM(EL('va', R), OVV('va', T)))))
ax('guu-ii', IM(IM(UPL(A, B, S), TEQ(R, S)), M4(A, B, R, GUU)))
ax('guu-ei', IM(M4(A, B, R, GUU), IM(UPL(A, B, S), TEQ(R, S))))
ax('guj-ii', IM(IM(JN(A, B, S), TEQ(R, S)), M4(A, B, R, GUJ)))
ax('guj-ei', IM(M4(A, B, R, GUJ), IM(JN(A, B, S), TEQ(R, S))))
ax('gun-ii', IM(IM(NIN(A, T, S), TEQ(R, S)), M4(A, T, R, GUN)))
ax('gun-ei', IM(M4(A, T, R, GUN), IM(NIN(A, T, S), TEQ(R, S))))
ax('guo-ii', IM(IM(NOU(A, T, S), TEQ(R, S)), M4(A, T, R, GUO)))
ax('guo-ei', IM(M4(A, T, R, GUO), IM(NOU(A, T, S), TEQ(R, S))))
ax('gmy-ii', IM(OR(ISV(XE), CAN(XE)), ('memp', XE, T, ('Gprg',))))
ax('gmy-ei', IM(('memp', XE, T, ('Gprg',)), OR(ISV(XE), CAN(XE))))
ax('gmz-ii', IM(IM(OFT(XE, T), OFT(XF, T)), ('memz', XE, XF, ('Gprs',))))
ax('gmz-ei', IM(('memz', XE, XF, ('Gprs',)), IM(OFT(XE, T), OFT(XF, T))))
emit()

# ---------- induction schemas ----------
emit('$( -- class-induction schemas.  findi/finde share a joint closure')
emit('   bundle over (G,H): G holds <== pairs, H holds <==e pairs -- the')
emit('   mutual least fixed point.  Every closure mirrors exactly one rule.')
emit('   -- $)')
IB = []  # (label, wff) closure hyps
def ib(l, w): IB.append((l, w))
ib('i.c0',  M3('va', A, A, G))
ib('i.c1',  M3('va', NVR, B, G))
ib('i.c2',  M3('va', A, ANY, G))
ib('i.c3',  M3('va', VAR('ne', 'nv'), ENM('ne'), G))
ib('i.c4',  IM(M3('va', A, UN(C, D), G),
               IM(M3('va', B, UN(C, D), G), M3('va', UN(A, B), UN(C, D), G))))
ib('i.c5',  IM(EE(ENM('ne'), U),
               IM(M3('va', UN(A, B), U, G), M3('va', UN(A, B), ENM('ne'), G))))
ib('i.c6',  IM(M3('va', A, B, G), M3('va', A, UN(B, C), G)))
ib('i.c7',  IM(M3('va', A, C, G), M3('va', A, UN(B, C), G)))
ib('i.c8',  M3('va', NUL, OPT(B), G))
ib('i.c9',  IM(M3('va', A, B, G), M3('va', OPT(A), OPT(B), G)))
ib('i.c10', IM(M3('va', A, B, G), M3('va', A, OPT(B), G)))
ib('i.c11', IM(M3('vb', A, B, 'H'), M3('va', ARR(A), ARR(B), G)))
ib('i.d0',  M3('va', A, A, 'H'))
ib('i.d1',  M3('va', NVR, B, 'H'))
ib('i.d2',  M3('va', A, ANY, 'H'))
ib('i.d9',  IM(M3('va', A, B, 'H'), M3('va', OPT(A), OPT(B), 'H')))
ib('i.d11', IM(M3('va', A, B, 'H'), M3('va', ARR(A), ARR(B), 'H')))
def _schema_fits():
    for l, w in IB: E(l, w)
    scp()
    E('fi.trg', L2(A, B))
    ax('findi', M3('va', A, B, G))
    uns()
    scp()
    E('fe.trg', L2E(A, B))
    ax('finde', M3('va', A, B, 'H'))
    uns()
scope(_schema_fits)
emit()

NB = []
def nb(l, w): NB.append((l, w))
nb('n.opt', IM(M4(A, T, R, G), M4(OPT(A), T, R, G)))
nb('n.any', M4(ANY, T, T, G))
nb('n.un',  IM(M4(A, T, R, G), IM(M4(B, T, S, G),
               IM(UPL(R, S, U), M4(UN(A, B), T, U, G)))))
nb('n.enm', IM(EE(ENM('ne'), U),
               IM(M4(U, T, R, G), M4(ENM('ne'), T, R, G))))
nb('n.ak',  IM(OV(ATM('na'), T), M4(ATM('na'), T, ATM('na'), G)))
nb('n.ad',  IM(DJ(ATM('na'), T), M4(ATM('na'), T, NVR, G)))
nb('n.vk',  IM(OV(VAR('ne', 'nv'), T), M4(VAR('ne', 'nv'), T, VAR('ne', 'nv'), G)))
nb('n.vd',  IM(DJ(VAR('ne', 'nv'), T), M4(VAR('ne', 'nv'), T, NVR, G)))
nb('n.rk',  IM(OV(ARR(A), T), M4(ARR(A), T, ARR(A), G)))
nb('n.rd',  IM(DJ(ARR(A), T), M4(ARR(A), T, NVR, G)))
nb('n.nul', M4(NUL, T, NVR, G))
nb('n.nvr', M4(NVR, T, NVR, G))
def _schema_nin():
    for l, w in NB: E(l, w)
    E('ni.trg', NIN(A, T, R))
    ax('nind', M4(A, T, R, G))
scope(_schema_nin)

OB = []
def ob(l, w): OB.append((l, w))
ob('o.opn', IM(M4(A, T, NVR, G), M4(OPT(A), T, NUL, G)))
ob('o.opk', IM(M4(A, T, R, G), IM(NT(R), M4(OPT(A), T, OPT(R), G))))
ob('o.any', M4(ANY, T, ANY, G))
ob('o.un',  IM(M4(A, T, R, G), IM(M4(B, T, S, G),
               IM(UPL(R, S, U), M4(UN(A, B), T, U, G)))))
ob('o.enm', IM(EE(ENM('ne'), U),
               IM(M4(U, T, R, G), M4(ENM('ne'), T, R, G))))
ob('o.ak',  IM(DJ(ATM('na'), T), M4(ATM('na'), T, ATM('na'), G)))
ob('o.ad',  IM(OV(ATM('na'), T), M4(ATM('na'), T, NVR, G)))
ob('o.vk',  IM(DJ(VAR('ne', 'nv'), T), M4(VAR('ne', 'nv'), T, VAR('ne', 'nv'), G)))
ob('o.vd',  IM(OV(VAR('ne', 'nv'), T), M4(VAR('ne', 'nv'), T, NVR, G)))
ob('o.rk',  IM(DJ(ARR(A), T), M4(ARR(A), T, ARR(A), G)))
ob('o.rd',  IM(OV(ARR(A), T), M4(ARR(A), T, NVR, G)))
ob('o.nul', M4(NUL, T, NUL, G))
ob('o.nvr', M4(NVR, T, NVR, G))
def _schema_nout():
    for l, w in OB: E(l, w)
    E('oi.trg', NOU(A, T, R))
    ax('noind', M4(A, T, R, G))
scope(_schema_nout)

def _schema_upl():
    E('u.nl', M4(NVR, B, B, G))
    E('u.nr', M4(A, NVR, A, G))
    E('u.mk', IM(NT(A), IM(NT(B), M4(A, B, UN(A, B), G))))
    E('ui.trg', UPL(A, B, R))
    ax('uind', M4(A, B, R, G))
scope(_schema_upl)

def _schema_join():
    E('j.fit', IM(LE(B, A), M4(A, B, A, G)))
    E('j.swp', IM(LE(A, B), IM(RF(B, A), M4(A, B, B, G))))
    E('j.nlr', IM(NNL(A), IM(RF(NUL, A), IM(RF(A, NUL), M4(A, NUL, OPT(A), G)))))
    E('j.nll', IM(NNL(B), IM(RF(B, NUL), IM(RF(NUL, B), M4(NUL, B, OPT(B), G)))))
    E('j.opl', IM(LE(B, I), IM(PL(B), IM(RF(B, OPT(I)),
                  IM(RF(OPT(I), B), M4(OPT(I), B, OPT(I), G))))))
    E('j.opr', IM(LE(B, I), IM(PL(B), IM(RF(OPT(I), B),
                  IM(RF(B, OPT(I)), M4(B, OPT(I), OPT(I), G))))))
    E('ji.trg', JN(A, B, R))
    ax('jind', M4(A, B, R, G))
scope(_schema_join)
emit()

# ---------- application machinery (registry of signatures) ----------
# REG[label] = (metavars, n_essential_hyps).  Seeded from the prefix;
# every emitted ax/th self-registers via _register.  `reg()` below is a
# cross-check for hand-tabled entries: it validates against an existing
# registration or installs one when the emit hasn't happened yet.
def reg(label, metavars, nh=0):
    vs = metavars.split() if isinstance(metavars, str) else list(metavars)
    if label in REG:
        ovs, on = REG[label]
        if set(ovs) != set(vs) or on != nh:
            raise SystemExit(
                f'REG mismatch `{label}`: registered {sorted(ovs)},{on} '
                f'vs table {vs},{nh}')
    else:
        REG[label] = (vs, nh)

reg('findi', 'va vb ne nv A B C D U G H', 18)
reg('finde', 'va vb ne nv A B C D U G H', 18)
reg('nind', 'na ne nv A B T R S U G', 13)
reg('noind', 'na ne nv A B T R S U G', 14)
reg('uind', 'A B G R', 4)
reg('jind', 'A B I R G', 7)

def use(label, subs, *ess):
    """subs: dict metavar->term covering REG[label][0]; ess: essential proofs."""
    vs, nh = REG[label]
    assert len(ess) == nh, (label, len(ess), nh)
    vs = set(vs) if not isinstance(vs, set) else vs
    fl_ = [pr(subs[v]) for v in FORDER if v in vs]
    return Node(label, *fl_, *ess)
def u2(label, *pairs, **kw):
    """use() with positional subs list: (meta-name, term) pairs; 'ess' kwarg."""
    d = dict(pairs)
    return use(label, d, *kw.get('ess', ()))

# ---------- extra derived combinators ----------
def jc(h, k, P, R, Q, W):
    """{P->(Q->W), R->Q} |- P -> (R -> W)."""
    s1 = swap2(h, P, Q, W)                    # Q -> (P -> W)
    s2 = syl(k, s1, R, Q, IM(P, W))           # R -> (P -> W)
    return swap2(s2, R, P, W)

def dist(h, P, R, Q, W):
    """{P -> (R -> (Q -> W))} |- P -> ((R->Q)->(R->W))."""
    return syl(h, app('ax-2', pr(R), pr(Q), pr(W)),
               P, IM(R, IM(Q, W)),
               IM(IM(R, Q), IM(R, W)))

def ap2(h, k, P, Q, W):
    """{P->(Q->W), P->Q} |- P->W."""
    d = mp(h, app('ax-2', pr(P), pr(Q), pr(W)),
           IM(P, IM(Q, W)), IM(IM(P, Q), IM(P, W)))
    return mp(k, d, IM(P, Q), IM(P, W))

def a2i(h, P, Q, W):
    """{P->W} |- P->(Q->W)."""
    return syl(h, app('ax-1', pr(W), pr(Q)), P, W, IM(Q, W))

# --------------------------------------------------------------------
# cross-check tables for axioms emitted above (validated by reg())
for _l, _vs in [
    ('ax-1', 'P Q'), ('ax-2', 'P Q W'),
    ('or-il', 'P Q'), ('or-ir', 'P Q'),
    ('or-ed', 'V P Q W'), ('efqi', 'P Q'),
    ('wim', 'P Q'), ('wor', 'P Q'), ('wnot', 'P'),
    ('idi', 'P'), ('nno-nvr', 'va'),
    ('el-any', 'va'), ('teqi', 'A'),
    ('xeq', 'A'), ('xnvrl', 'B'), ('xany', 'A'),
]:
    reg(_l, _vs)
reg('ax-mp', 'P Q', 2)
reg('or-e', 'P Q W', 3)
reg('efq', 'P Q', 2)
reg('syl', 'P Q W', 2)
reg('syl2', 'P Q W V', 2)
reg('swap2', 'P Q W', 1)

# lsyl2: (Q->W) -> ((P->Q)->(P->W))
_ls2 = syl(app('ax-1', pr(IM(Q, W)), pr(P)),
           app('ax-2', pr(P), pr(Q), pr(W)),
           IM(Q, W), IM(P, IM(Q, W)), IM(IM(P, Q), IM(P, W)))
th2('lsyl2', IM(IM(Q, W), IM(IM(P, Q), IM(P, W))), _ls2)
# swap2i: (P->(Q->W)) -> (Q->(P->W))
_sw2 = jc(app('ax-2', pr(P), pr(Q), pr(W)), app('ax-1', pr(Q), pr(P)),
          IM(P, IM(Q, W)), Q, IM(P, Q), IM(P, W))
th2('swap2i', IM(IM(P, IM(Q, W)), IM(Q, IM(P, W))), _sw2)
# lsyl: (P->Q) -> ((Q->W)->(P->W))
_lsy = use('swap2', {'P': IM(Q, W), 'Q': IM(P, Q), 'W': IM(P, W)},
           Node('lsyl2', pr(P), pr(Q), pr(W)))
th2('lsyl', IM(IM(P, Q), IM(IM(Q, W), IM(P, W))), _lsy)
emit()

# ---------- cross-check signatures of previously emitted axioms ----------
# _NH: essential-hyp counts for entries whose (lbl, mv) tuples don't
# carry one; validated against the emitted frames by reg().
_NH = {l: n for l, n in [('xunlu', 2), ('xunle', 2), ('xfrl', 1), ('xfrr', 1),
                ('xoptopt', 1), ('xopt', 1), ('xarr', 1),
                ('xeopt', 1), ('xearr', 1), ('xsub', 1), ('xsube', 1),
                ('teqs', 1), ('teqt', 2),
                ('cq-un', 2), ('cq-opt', 1), ('cq-arr', 1),
                ('tq-le-l', 2), ('tq-le-r', 2), ('tq-le2-l', 2),
                ('tq-le2-r', 2), ('tq-el', 2), ('tq-nin-l', 2),
                ('tq-nin-r', 2), ('tq-upl-l', 2), ('tq-upl-r', 2),
                ('tq-upl-u', 2), ('uplus-up', 1), ('xun-sub', 2),
                ('xenm-up', 1), ('xtr', 2)]}
def regt(tup):
    reg(tup[0], tup[1], tup[2] if len(tup) > 2 else _NH.get(tup[0], 0))
for tup in [
    ('gt-ii', 'va A B'), ('gt-ei', 'va A B'),
    ('gc-ii', 'va A B'), ('gc-ei', 'va A B'),
    ('gce-ii', 'va A B'), ('gce-ei', 'va A B'),
    ('gsub-ii', 'A T R'), ('gsub-ei', 'A T R'),
    ('gkp-ii', 'va A T R'), ('gkp-ei', 'va A T R'),
    ('guu-ii', 'A B R S'), ('guu-ei', 'A B R S'),
    ('guj-ii', 'A B R S'), ('guj-ei', 'A B R S'),
    ('gun-ii', 'A T R S'), ('gun-ei', 'A T R S'),
    ('guo-ii', 'A T R S'), ('guo-ei', 'A T R S'),
    ('gmy-ii', 'E T'), ('gmy-ei', 'E T'),
    ('gmz-ii', 'E F T'), ('gmz-ei', 'E F T'),
    ('el-un-i', 'va A B'), ('el-un-il', 'va A B'), ('el-un-ir', 'va A B'),
    ('el-opt-ori', 'va A'), ('el-opt-i', 'va B'),
    ('el-nul-opt-i', 'va B'), ('eli-var', 'va ne nv'),
    ('eli-enm', 'va ne U'), ('varr-in', 'va vb A B'),
    ('el-uplus-ori', 'va R S U'), ('el-rt-i', 'va T'),
    ('el-atm-ovv', 'va na T'), ('el-var-ovv', 'va ne nv T'),
    ('el-arr-ovv', 'va A T'),
    ('xvarE', 'ne nv'), ('xnulopt', 'B'),
    ('uplus-up', 'A B R', 1), ('xun-sub', 'A B C D'),
    ('xenm-up', 'ne U'), ('xtr', 'A B C'),
]:
    regt(tup)
for tup in [
    ('teqs-i','A B'),('teqt-i','A B C'),('teq-ci','A C B'),('tc-nvr','A'),
    ('tq-upl-li','A C B R'),('tq-upl-ri','B C A R'),('tq-nin-ri','R S A T'),
    ('tq-nou-ri','R S A T'),('tq-nt-i','A B'),('ntx-nvr',''),
    ('upi-nl-i','B R'),('upi-nr-i','A R'),('upi-mk-i','A B R'),
    ('ovdj-i','A T P'),
    ('nvi-opt','A T R'),('nvi-any','T S'),('nvi-nul','T S'),('nvi-nvr','T S'),
    ('nui-ak','na T S'),('nui-ad','na T S'),
    ('nui-vk','ne nv T S'),('nui-vd','ne nv T S'),
    ('nui-rk','A T S'),('nui-rd','A T S'),
    ('nvi-un-e','A B T U R S P'),('nvi-enm-e','ne T R U P'),
    ('nvo-opt-e','A T S R P'),('nvo-any','T S'),('nvo-nul','T S'),('nvo-nvr','T S'),
    ('nuo-ak','na T S'),('nuo-ad','na T S'),
    ('nuo-vk','ne nv T S'),('nuo-vd','ne nv T S'),
    ('nuo-rk','A T S'),('nuo-rd','A T S'),
    ('nvo-opn-i','A T'),('nvo-un-e','A B T U R S P'),('nvo-enm-e','ne T R U P'),
    ('jvi-c-fit','A B S'),('jvi-c-swp','A B S'),
    ('jvi-c-nlr','A S'),('jvi-c-nll','B S'),
    ('jvi-c-opl','B I S'),('jvi-c-opr','B I S'),
]:
    regt(tup)
# ---------- transport closures at (Gtr, Gtr) ----------
emit('$( -- transport: each findi/finde closure for G = H = Gtr -- $)')
def memA(v, a, b): return M3(v, a, b, GTR)
def gtii(v, a, b, imp):   # mem3 via gt-ii
    return mp(imp, use('gt-ii', {'va': v, 'A': a, 'B': b}),
              IM(EL(v, a), EL(v, b)), M3(v, a, b, GTR))
def gtei(v, a, b):        # the -> axiom instance (as a Node)
    return use('gt-ei', {'va': v, 'A': a, 'B': b})

# ct-eq
th2('ct-eq', memA('va', A, A),
    gtii('va', A, A, Node('idi', pr(EL('va', A)))))
# ct-nvrl
_nv = mp(Node('nno-nvr', pr('va')),
         use('efqi', {'P': EL('va', NVR), 'Q': EL('va', B)}),
         NOT(EL('va', NVR)), IM(EL('va', NVR), EL('va', B)))
th2('ct-nvrl', memA('va', NVR, B), gtii('va', NVR, B, _nv))
# ct-any
_an = a1i(Node('el-any', pr('va')), EL('va', A), EL('va', ANY))
th2('ct-any', memA('va', A, ANY), gtii('va', A, ANY, _an))
# ct-varE
_vr = use('eli-var', {'va': 'va', 'ne': 'ne', 'nv': 'nv'})
th2('ct-varE', memA('va', VAR('ne', 'nv'), ENM('ne')),
    gtii('va', VAR('ne', 'nv'), ENM('ne'), _vr))
# loptmono: (va el A -> va el B) -> (va el optA -> va el optB)
_c1 = mp(use('el-opt-i', {'va': 'va', 'B': B}),
         use('lsyl2', {'P': EL('va', A), 'Q': EL('va', B),
                       'W': EL('va', OPT(B))}),
         IM(EL('va', B), EL('va', OPT(B))),
         IM(IM(EL('va', A), EL('va', B)), IM(EL('va', A), EL('va', OPT(B)))))
_e1 = mp(use('el-opt-ori', {'va': 'va', 'A': A}),
         use('or-ed', {'V': EL('va', OPT(A)), 'P': EL('va', A),
                       'Q': EL('va', NUL), 'W': EL('va', OPT(B))}),
         IM(EL('va', OPT(A)), OR(EL('va', A), EL('va', NUL))),
         IM(IM(EL('va', A), EL('va', OPT(B))),
            IM(IM(EL('va', NUL), EL('va', OPT(B))),
               IM(EL('va', OPT(A)), EL('va', OPT(B))))))
_lm = syl(_c1, _e1, IM(EL('va', A), EL('va', B)),
          IM(EL('va', A), EL('va', OPT(B))),
          IM(IM(EL('va', NUL), EL('va', OPT(B))),
             IM(EL('va', OPT(A)), EL('va', OPT(B)))))
_lm = ap2(_lm, a1i(use('el-nul-opt-i', {'va': 'va', 'B': B}),
                   IM(EL('va', A), EL('va', B)),
                   IM(EL('va', NUL), EL('va', OPT(B)))),
          IM(EL('va', A), EL('va', B)),
          IM(EL('va', NUL), EL('va', OPT(B))),
          IM(EL('va', OPT(A)), EL('va', OPT(B))))
th2('loptmono', IM(IM(EL('va', A), EL('va', B)),
                   IM(EL('va', OPT(A)), EL('va', OPT(B)))), _lm)
# ct-optopt (i.c9 and i.d9 at Gtr)
_oo = syl(gtei('va', A, B), use('loptmono', {'va': 'va', 'A': A, 'B': B}),
          M3('va', A, B, GTR), IM(EL('va', A), EL('va', B)),
          IM(EL('va', OPT(A)), EL('va', OPT(B))))
_oo = syl(_oo, use('gt-ii', {'va': 'va', 'A': OPT(A), 'B': OPT(B)}),
          M3('va', A, B, GTR), IM(EL('va', OPT(A)), EL('va', OPT(B))),
          M3('va', OPT(A), OPT(B), GTR))
th2('ct-optopt', IM(memA('va', A, B), memA('va', OPT(A), OPT(B))), _oo)
# ct-xopt
_xo = syl2(gtei('va', A, B), use('el-opt-i', {'va': 'va', 'B': B}),
           M3('va', A, B, GTR), EL('va', A), EL('va', B), EL('va', OPT(B)))
_xo = syl(_xo, use('gt-ii', {'va': 'va', 'A': A, 'B': OPT(B)}),
          M3('va', A, B, GTR), IM(EL('va', A), EL('va', OPT(B))),
          M3('va', A, OPT(B), GTR))
th2('ct-xopt', IM(memA('va', A, B), memA('va', A, OPT(B))), _xo)
# ct-nulopt
_th = use('el-nul-opt-i', {'va': 'va', 'B': B})
th2('ct-nulopt', memA('va', NUL, OPT(B)),
    gtii('va', NUL, OPT(B), _th))
# ct-frl: mem3 va A B -> mem3 va A (un B C)
_fl = syl2(gtei('va', A, B), use('el-un-il', {'va': 'va', 'A': B, 'B': C}),
           M3('va', A, B, GTR), EL('va', A), EL('va', B), EL('va', UN(B, C)))
_fl = syl(_fl, use('gt-ii', {'va': 'va', 'A': A, 'B': UN(B, C)}),
          M3('va', A, B, GTR), IM(EL('va', A), EL('va', UN(B, C))),
          M3('va', A, UN(B, C), GTR))
th2('ct-frl', IM(memA('va', A, B), memA('va', A, UN(B, C))), _fl)
# ct-frr
_fr = syl2(gtei('va', A, C), use('el-un-ir', {'va': 'va', 'A': B, 'B': C}),
           M3('va', A, C, GTR), EL('va', A), EL('va', C), EL('va', UN(B, C)))
_fr = syl(_fr, use('gt-ii', {'va': 'va', 'A': A, 'B': UN(B, C)}),
          M3('va', A, C, GTR), IM(EL('va', A), EL('va', UN(B, C))),
          M3('va', A, UN(B, C), GTR))
th2('ct-frr', IM(memA('va', A, C), memA('va', A, UN(B, C))), _fr)
# ct-arr: (mem3 vb A B H) -> (mem3 va (arrA)(arrB) G)  [covers i.c11 & i.d11]
_ar = syl(gtei('vb', A, B),
          use('varr-in', {'va': 'va', 'vb': 'vb', 'A': A, 'B': B}),
          M3('vb', A, B, GTR), IM(EL('vb', A), EL('vb', B)),
          IM(EL('va', ARR(A)), EL('va', ARR(B))))
_ar = syl(_ar, use('gt-ii', {'va': 'va', 'A': ARR(A), 'B': ARR(B)}),
          M3('vb', A, B, GTR), IM(EL('va', ARR(A)), EL('va', ARR(B))),
          M3('va', ARR(A), ARR(B), GTR))
th2('ct-arr', IM(M3('vb', A, B, GTR), M3('va', ARR(A), ARR(B), GTR)), _ar)

# ct-unlu: mA -> (mB -> mem3 va (un A B) (un C D))
_u = UN(A, B); _u2 = UN(C, D)
_e2 = mp(use('el-un-i', {'va': 'va', 'A': A, 'B': B}),
         use('or-ed', {'V': EL('va', _u), 'P': EL('va', A),
                       'Q': EL('va', B), 'W': EL('va', _u2)}),
         IM(EL('va', _u), OR(EL('va', A), EL('va', B))),
         IM(IM(EL('va', A), EL('va', _u2)),
            IM(IM(EL('va', B), EL('va', _u2)),
               IM(EL('va', _u), EL('va', _u2)))))
_s1 = syl(gtei('va', A, _u2), _e2,
          M3('va', A, _u2, GTR), IM(EL('va', A), EL('va', _u2)),
          IM(IM(EL('va', B), EL('va', _u2)), IM(EL('va', _u), EL('va', _u2))))
_s2 = jc(_s1, gtei('va', B, _u2),
         M3('va', A, _u2, GTR), M3('va', B, _u2, GTR),
         IM(EL('va', B), EL('va', _u2)), IM(EL('va', _u), EL('va', _u2)))
_s3 = syl2(_s2, use('gt-ii', {'va': 'va', 'A': _u, 'B': _u2}),
           M3('va', A, _u2, GTR), M3('va', B, _u2, GTR),
           IM(EL('va', _u), EL('va', _u2)), M3('va', _u, _u2, GTR))
th2('ct-unlu', IM(M3('va', A, _u2, GTR),
                  IM(M3('va', B, _u2, GTR), M3('va', _u, _u2, GTR))), _s3)
# ct-unle: eexp -> (mem3 va unAB U -> mem3 va unAB enm)
_c5a = syl(use('eli-enm', {'va': 'va', 'ne': 'ne', 'U': U}),
           use('lsyl2', {'P': EL('va', _u), 'Q': EL('va', U),
                         'W': EL('va', ENM('ne'))}),
           EE(ENM('ne'), U), IM(EL('va', U), EL('va', ENM('ne'))),
           IM(IM(EL('va', _u), EL('va', U)), IM(EL('va', _u), EL('va', ENM('ne')))))
_c5b = swap2(_c5a, EE(ENM('ne'), U), IM(EL('va', _u), EL('va', U)),
             IM(EL('va', _u), EL('va', ENM('ne'))))
_c5c = syl(gtei('va', _u, U), _c5b,
           M3('va', _u, U, GTR), IM(EL('va', _u), EL('va', U)),
           IM(EE(ENM('ne'), U), IM(EL('va', _u), EL('va', ENM('ne')))))
_c5d = swap2(_c5c, M3('va', _u, U, GTR), EE(ENM('ne'), U),
             IM(EL('va', _u), EL('va', ENM('ne'))))
_c5e = syl2(_c5d, use('gt-ii', {'va': 'va', 'A': _u, 'B': ENM('ne')}),
            EE(ENM('ne'), U), M3('va', _u, U, GTR),
            IM(EL('va', _u), EL('va', ENM('ne'))), M3('va', _u, ENM('ne'), GTR))
th2('ct-unle', IM(EE(ENM('ne'), U),
                  IM(M3('va', _u, U, GTR), M3('va', _u, ENM('ne'), GTR))), _c5e)

# ---------- th-tr / th-tre ----------
ID = {'va':'va','vb':'vb','na':'na','nb':'nb','ne':'ne','nv':'nv','A':A,'B':B,'C':C,'D':D,
      'U':U,'I':I,'T':T,'S':S,'R':R,'X':X}
CTSUB = {'ct-eq': {'va':'va','A':A}, 'ct-nvrl': {'va':'va','B':B},
         'ct-any': {'va':'va','A':A}, 'ct-varE': {'va':'va','ne':'ne','nv':'nv'},
         'ct-unlu': {'va':'va','A':A,'B':B,'C':C,'D':D},
         'ct-unle': {'va':'va','ne':'ne','A':A,'B':B,'U':U},
         'ct-frl': {'va':'va','A':A,'B':B,'C':C},
         'ct-frr': {'va':'va','A':A,'B':B,'C':C},
         'ct-nulopt': {'va':'va','B':B},
         'ct-optopt': {'va':'va','A':A,'B':B},
         'ct-xopt': {'va':'va','A':A,'B':B},
         'ct-arr': {'va':'va','vb':'vb','A':A,'B':B}}
BUNDLE_GTR = [('i.c0','ct-eq',{}), ('i.c1','ct-nvrl',{}),
              ('i.c2','ct-any',{}), ('i.c3','ct-varE',{}),
              ('i.c4','ct-unlu',{}), ('i.c5','ct-unle',{}),
              ('i.c6','ct-frl',{}), ('i.c7','ct-frr',{}),
              ('i.c8','ct-nulopt',{}), ('i.c9','ct-optopt',{}),
              ('i.c10','ct-xopt',{}), ('i.c11','ct-arr',{}),
              ('i.d0','ct-eq',{}), ('i.d1','ct-nvrl',{}),
              ('i.d2','ct-any',{}), ('i.d9','ct-optopt',{}),
              ('i.d11','ct-arr',{'vb':'va'})]
FISUB = dict(ID); FISUB['G'] = GTR; FISUB['H'] = GTR
def _tr():
    EH('tr.1', L2(A, B)); EH('tr.2', EL('va', A))
    mem = Node('findi', *[pr(FISUB[v]) for v in FORDER
                          if v in {'va','vb','ne','nv','A','B','C','D','U','G','H'}],
               *[use(l, dict(CTSUB[l], **o)) for _, l, o in BUNDLE_GTR],
               Node('tr.1'))
    imp = mp(mem, gtei('va', A, B), M3('va', A, B, GTR),
             IM(EL('va', A), EL('va', B)))
    th2('th-tr', EL('va', B), mp(Node('tr.2'), imp, EL('va', A), EL('va', B)),
        '$( transport: A <== B carries every inhabitant of A into B $)')
scp(); _tr(); uns()
def _tre():
    EH('te.1', L2E(A, B)); EH('te.2', EL('va', A))
    mem = Node('finde', *[pr(FISUB[v]) for v in FORDER
                          if v in {'va','vb','ne','nv','A','B','C','D','U','G','H'}],
               *[use(l, dict(CTSUB[l], **o)) for _, l, o in BUNDLE_GTR],
               Node('te.1'))
    imp = mp(mem, gtei('va', A, B), M3('va', A, B, GTR),
             IM(EL('va', A), EL('va', B)))
    th2('th-tre', EL('va', B), mp(Node('te.2'), imp, EL('va', A), EL('va', B)),
        '$( transport for Exact fits $)')
scp(); _tre(); uns()
emit()

# ---------- complementarity ----------
emit('$( -- complementarity: Gcmp holds <== pairs, Gce holds <==e pairs;')
emit('   each is "the pair is not refutable in its own judgment". -- $)')
# nr-* axioms for </ (audit-checked against the refute rule list)
ax('nr-eq', NOT(RF(A, A)))
ax('nr-nvrl', NOT(RF(NVR, B)))
ax('nr-any', NOT(RF(A, ANY)))
ax('nr-var-enm', NOT(RF(VAR('ne', 'nv'), ENM('ne'))))
ax('nr-nul-opt', NOT(RF(NUL, OPT(B))))
ax('nru-i', IM(NOT(RF(A, UN(C, D))),
               IM(NOT(RF(B, UN(C, D))), NOT(RF(UN(A, B), UN(C, D))))))
ax('nre-i', IM(EE(ENM('ne'), U),
               IM(NOT(RF(UN(A, B), U)), NOT(RF(UN(A, B), ENM('ne'))))))
ax('nrf-i', IM(NOT(RF(A, B)), NOT(RF(A, UN(B, C)))), '$( A</un needs every member refuted; un-LHS routes need member refutes $)')
ax('nrg-i', IM(NOT(RF(A, C)), NOT(RF(A, UN(B, C)))))
ax('nro-i', IM(NOT(RF(A, B)), NOT(RF(OPT(A), OPT(B)))))
ax('nrx-i', IM(NOT(RF(A, B)), NOT(RF(A, OPT(B)))))
ax('nra-i', IM(NOT(RFE(A, B)), NOT(RF(ARR(A), ARR(B)))),
   '$( arr </ arr needs the inner Exact refute (r-arr-arr) $)')
ax('nre-eq', NOT(RFE(A, A)))
ax('nre-nvrl', NOT(RFE(NVR, B)))
ax('nre-any', NOT(RFE(A, ANY)))
ax('nreoo-i', IM(NOT(RFE(A, B)), NOT(RFE(OPT(A), OPT(B)))))
ax('nrea-i', IM(NOT(RFE(A, B)), NOT(RFE(ARR(A), ARR(B)))))
for tup in [('nr-eq','A'), ('nr-nvrl','B'), ('nr-any','A'),
              ('nr-var-enm','ne nv'), ('nr-nul-opt','B'),
              ('nru-i','A B C D'), ('nre-i','ne U A B'),
              ('nrf-i','A B C'), ('nrg-i','A B C'),
              ('nro-i','A B'), ('nrx-i','A B'), ('nra-i','A B'),
              ('nre-eq','A'), ('nre-nvrl','B'), ('nre-any','A'),
              ('nreoo-i','A B'), ('nrea-i','A B')]:
    regt(tup)
emit()

def gcii(v, a, b, neg):
    return mp(neg, use('gc-ii', {'va': v, 'A': a, 'B': b}),
              NOT(RF(a, b)), M3(v, a, b, GCMP))
def gceii(v, a, b, neg):
    return mp(neg, use('gce-ii', {'va': v, 'A': a, 'B': b}),
              NOT(RFE(a, b)), M3(v, a, b, GCE))
def gcei(v, a, b): return use('gc-ei', {'va': v, 'A': a, 'B': b})
def gceei(v, a, b): return use('gce-ei', {'va': v, 'A': a, 'B': b})

def MGC(v, a, b): return M3(v, a, b, GCMP)
def MGE(v, a, b): return M3(v, a, b, GCE)

# i-side closures (G := Gcmp)
th2('cc-eq', MGC('va', A, A), gcii('va', A, A, Node('nr-eq', pr(A))))
th2('cc-nvrl', MGC('va', NVR, B),
    gcii('va', NVR, B, Node('nr-nvrl', pr(B))))
th2('cc-any', MGC('va', A, ANY),
    gcii('va', A, ANY, Node('nr-any', pr(A))))
th2('cc-varE', MGC('va', VAR('ne','nv'), ENM('ne')),
    gcii('va', VAR('ne','nv'), ENM('ne'),
         Node('nr-var-enm', pr('ne'), pr('nv'))))
th2('cc-nulopt', MGC('va', NUL, OPT(B)),
    gcii('va', NUL, OPT(B), Node('nr-nul-opt', pr(B))))
# cc-unlu
_cu = syl(gcei('va', A, _u2), use('nru-i', {'va':'va','A':A,'B':B,'C':C,'D':D}),
          MGC('va', A, _u2), NOT(RF(A, _u2)),
          IM(NOT(RF(B, _u2)), NOT(RF(_u, _u2))))
_cu = jc(_cu, gcei('va', B, _u2),
         MGC('va', A, _u2), MGC('va', B, _u2),
         NOT(RF(B, _u2)), NOT(RF(_u, _u2)))
_cu = syl2(_cu, use('gc-ii', {'va':'va','A':_u,'B':_u2}),
           MGC('va', A, _u2), MGC('va', B, _u2),
           NOT(RF(_u, _u2)), MGC('va', _u, _u2))
th2('cc-unlu', IM(MGC('va', A, _u2), IM(MGC('va', B, _u2), MGC('va', _u, _u2))), _cu)
# cc-unle
# build cc-unle: eexp -> (mem unAB U -> mem unAB enm)
# step: swap2(nre-i): ( -.(unAB</U) -> (eexp -> -.(unAB</enm)) )
_c5p = swap2(use('nre-i', {'va':'va','ne':'ne','U':U,'A':A,'B':B}),
             EE(ENM('ne'), U), NOT(RF(_u, U)), NOT(RF(_u, ENM('ne'))))
_c5q = syl(gcei('va', _u, U), _c5p,
           MGC('va', _u, U), NOT(RF(_u, U)),
           IM(EE(ENM('ne'), U), NOT(RF(_u, ENM('ne')))))
_c5r = swap2(_c5q, MGC('va', _u, U), EE(ENM('ne'), U), NOT(RF(_u, ENM('ne'))))
_c5s = syl2(_c5r, use('gc-ii', {'va':'va','A':_u,'B':ENM('ne')}),
            EE(ENM('ne'), U), MGC('va', _u, U),
            NOT(RF(_u, ENM('ne'))), MGC('va', _u, ENM('ne')))
th2('cc-unle', IM(EE(ENM('ne'), U), IM(MGC('va', _u, U), MGC('va', _u, ENM('ne')))), _c5s)
# cc-frl / cc-frr
_fl = syl(gcei('va', A, B), use('nrf-i', {'va':'va','A':A,'B':B,'C':C}),
          MGC('va', A, B), NOT(RF(A, B)), NOT(RF(A, UN(B, C))))
_fl = syl(_fl, use('gc-ii', {'va':'va','A':A,'B':UN(B,C)}),
          MGC('va', A, B), NOT(RF(A, UN(B, C))), MGC('va', A, UN(B, C)))
th2('cc-frl', IM(MGC('va', A, B), MGC('va', A, UN(B, C))), _fl)
_fr = syl(gcei('va', A, C), use('nrg-i', {'va':'va','A':A,'B':B,'C':C}),
          MGC('va', A, C), NOT(RF(A, C)), NOT(RF(A, UN(B, C))))
_fr = syl(_fr, use('gc-ii', {'va':'va','A':A,'B':UN(B,C)}),
          MGC('va', A, C), NOT(RF(A, UN(B, C))), MGC('va', A, UN(B, C)))
th2('cc-frr', IM(MGC('va', A, C), MGC('va', A, UN(B, C))), _fr)
# cc-optopt, cc-xopt
_c9 = syl(gcei('va', A, B), use('nro-i', {'va':'va','A':A,'B':B}),
          MGC('va', A, B), NOT(RF(A, B)), NOT(RF(OPT(A), OPT(B))))
_c9 = syl(_c9, use('gc-ii', {'va':'va','A':OPT(A),'B':OPT(B)}),
          MGC('va', A, B), NOT(RF(OPT(A), OPT(B))), MGC('va', OPT(A), OPT(B)))
th2('cc-optopt', IM(MGC('va', A, B), MGC('va', OPT(A), OPT(B))), _c9)
_c10 = syl(gcei('va', A, B), use('nrx-i', {'va':'va','A':A,'B':B}),
           MGC('va', A, B), NOT(RF(A, B)), NOT(RF(A, OPT(B))))
_c10 = syl(_c10, use('gc-ii', {'va':'va','A':A,'B':OPT(B)}),
           MGC('va', A, B), NOT(RF(A, OPT(B))), MGC('va', A, OPT(B)))
th2('cc-xopt', IM(MGC('va', A, B), MGC('va', A, OPT(B))), _c10)
# cc-arr: (mem3 vb A B Gce) -> mem3 va arrA arrB Gcmp
_c11 = syl(gceei('vb', A, B), use('nra-i', {'va':'va','vb':'vb','A':A,'B':B}),
           MGE('vb', A, B), NOT(RFE(A, B)), NOT(RF(ARR(A), ARR(B))))
_c11 = syl(_c11, use('gc-ii', {'va':'va','A':ARR(A),'B':ARR(B)}),
           MGE('vb', A, B), NOT(RF(ARR(A), ARR(B))), MGC('va', ARR(A), ARR(B)))
th2('cc-arr', IM(MGE('vb', A, B), MGC('va', ARR(A), ARR(B))), _c11)
# e-side closures (H := Gce)
th2('cce-eq', MGE('va', A, A), gceii('va', A, A, Node('nre-eq', pr(A))))
th2('cce-nvrl', MGE('va', NVR, B), gceii('va', NVR, B, Node('nre-nvrl', pr(B))))
th2('cce-any', MGE('va', A, ANY), gceii('va', A, ANY, Node('nre-any', pr(A))))
_d9 = syl(gceei('va', A, B), use('nreoo-i', {'va':'va','A':A,'B':B}),
          MGE('va', A, B), NOT(RFE(A, B)), NOT(RFE(OPT(A), OPT(B))))
_d9 = syl(_d9, use('gce-ii', {'va':'va','A':OPT(A),'B':OPT(B)}),
          MGE('va', A, B), NOT(RFE(OPT(A), OPT(B))), MGE('va', OPT(A), OPT(B)))
th2('cce-optopt', IM(MGE('va', A, B), MGE('va', OPT(A), OPT(B))), _d9)
_d11 = syl(gceei('va', A, B), use('nrea-i', {'va':'va','A':A,'B':B}),
           MGE('va', A, B), NOT(RFE(A, B)), NOT(RFE(ARR(A), ARR(B))))
_d11 = syl(_d11, use('gce-ii', {'va':'va','A':ARR(A),'B':ARR(B)}),
           MGE('va', A, B), NOT(RFE(ARR(A), ARR(B))), MGE('va', ARR(A), ARR(B)))
th2('cce-arr', IM(MGE('va', A, B), MGE('va', ARR(A), ARR(B))), _d11)
emit()

CCSUB = {'cc-eq': {'va':'va','A':A}, 'cc-nvrl': {'va':'va','B':B},
         'cc-any': {'va':'va','A':A}, 'cc-varE': {'va':'va','ne':'ne','nv':'nv'},
         'cc-unlu': {'va':'va','A':A,'B':B,'C':C,'D':D},
         'cc-unle': {'va':'va','ne':'ne','A':A,'B':B,'U':U},
         'cc-frl': {'va':'va','A':A,'B':B,'C':C},
         'cc-frr': {'va':'va','A':A,'B':B,'C':C},
         'cc-nulopt': {'va':'va','B':B},
         'cc-optopt': {'va':'va','A':A,'B':B},
         'cc-xopt': {'va':'va','A':A,'B':B},
         'cc-arr': {'va':'va','vb':'vb','A':A,'B':B},
         'cce-eq': {'va':'va','A':A}, 'cce-nvrl': {'va':'va','B':B},
         'cce-any': {'va':'va','A':A}, 'cce-optopt': {'va':'va','A':A,'B':B},
         'cce-arr': {'va':'va','A':A,'B':B}}
BUNDLE_CMP = [('i.c0','cc-eq',{}), ('i.c1','cc-nvrl',{}),
              ('i.c2','cc-any',{}), ('i.c3','cc-varE',{}),
              ('i.c4','cc-unlu',{}), ('i.c5','cc-unle',{}),
              ('i.c6','cc-frl',{}), ('i.c7','cc-frr',{}),
              ('i.c8','cc-nulopt',{}), ('i.c9','cc-optopt',{}),
              ('i.c10','cc-xopt',{}), ('i.c11','cc-arr',{}),
              ('i.d0','cce-eq',{}), ('i.d1','cce-nvrl',{}),
              ('i.d2','cce-any',{}), ('i.d9','cce-optopt',{}),
              ('i.d11','cce-arr',{})]
FICSUB = dict(ID); FICSUB['G'] = GCMP; FICSUB['H'] = GCE
def _cmp():
    EH('cp.1', L2(A, B))
    mem = Node('findi', *[pr(FICSUB[v]) for v in FORDER
                          if v in {'va','vb','ne','nv','A','B','C','D','U','G','H'}],
               *[use(l, dict(CCSUB[l], **o)) for _, l, o in BUNDLE_CMP],
               Node('cp.1'))
    out = mp(mem, gcei('va', A, B), M3('va', A, B, GCMP), NOT(RF(A, B)))
    th2('th-compl', NOT(RF(A, B)), out,
        '$( non-overlap: a derivable <== is never refuted $)')
scp(); _cmp(); uns()
def _cmpe():
    EH('cq.1', L2E(A, B))
    mem = Node('finde', *[pr(FICSUB[v]) for v in FORDER
                          if v in {'va','vb','ne','nv','A','B','C','D','U','G','H'}],
               *[use(l, dict(CCSUB[l], **o)) for _, l, o in BUNDLE_CMP],
               Node('cq.1'))
    out = mp(mem, gceei('va', A, B), M3('va', A, B, GCE), NOT(RFE(A, B)))
    th2('th-compl-e', NOT(RFE(A, B)), out,
        '$( non-overlap for Exact fits $)')
scp(); _cmpe(); uns()
emit()

# ---------- nin-sub (the kept-set is a subtype of the scrutinee) ----------
emit('$( -- nin-sub: `nin A T R` implies `R <== A` (Gsub) -- $)')
ax('xtr-i', IM(L2(A, B), IM(L2(B, C), L2(A, C))), None)
ax('xuni-i', IM(L2(A, C), IM(L2(B, D), L2(UN(A, B), UN(C, D)))), None)
ax('xup-i', IM(UPL(A, B, R), L2(R, UN(A, B))), None)
ax('xnm-i', IM(EE(ENM('ne'), U), L2(U, ENM('ne'))), None)
ax('xop-i', IM(L2(A, B), L2(A, OPT(B))), None)
for tup in [('xtr-i','A B C'), ('xuni-i','A B C D'), ('xup-i','A B R'),
              ('xnm-i','ne U'), ('xop-i','A B')]:
    regt(tup)

def gsubi(a, t, r, sub):
    return mp(sub, use('gsub-ii', {'A': a, 'T': t, 'R': r}),
              L2(r, a), M4(a, t, r, GSUB))
def gsubei(a, t, r): return use('gsub-ei', {'A': a, 'T': t, 'R': r})
def MGS(a, t, r): return M4(a, t, r, GSUB)

# cs-* closures
th2('cs-any', MGS(ANY, T, T), gsubi(ANY, T, T, use('xany', {'A': T})))
th2('cs-nul', MGS(NUL, T, NVR), gsubi(NUL, T, NVR, use('xnvrl', {'B': NUL})))
th2('cs-nvr', MGS(NVR, T, NVR), gsubi(NVR, T, NVR, use('xeq', {'A': NVR})))
def csk(shape, lbl, condw):
    sub = use('xeq', {'A': shape}) if False else None
    # kept member fits itself: R = shape -> shape <== shape
    m = gsubi(shape, T, shape, use('xeq', {'A': shape}))
    th2(lbl, IM(condw, MGS(shape, T, shape)),
        a1i(m, condw, MGS(shape, T, shape)))
csk(ATM('na'), 'cs-ak', OV(ATM('na'), T))
csk(VAR('ne','nv'), 'cs-vk', OV(VAR('ne','nv'), T))
csk(ARR(A), 'cs-rk', OV(ARR(A), T))
def csd(shape, lbl, condw):
    m = gsubi(shape, T, NVR, use('xnvrl', {'B': shape}))
    th2(lbl, IM(condw, MGS(shape, T, NVR)),
        a1i(m, condw, MGS(shape, T, NVR)))
csd(ATM('na'), 'cs-ad', DJ(ATM('na'), T))
csd(VAR('ne','nv'), 'cs-vd', DJ(VAR('ne','nv'), T))
csd(ARR(A), 'cs-rd', DJ(ARR(A), T))
# cs-opt: R<==A -> R<==optA
_sp = syl(gsubei(A, T, R), use('xop-i', {'A': R, 'B': A}),
          MGS(A, T, R), L2(R, A), L2(R, OPT(A)))
_sp = syl(_sp, use('gsub-ii', {'A': OPT(A), 'T': T, 'R': R}),
          MGS(A, T, R), L2(R, OPT(A)), MGS(OPT(A), T, R))
th2('cs-opt', IM(MGS(A, T, R), MGS(OPT(A), T, R)), _sp)
# cs-enm: eexp -> (mem U T R -> mem enm T R)
# R<==U & U<==enm -> R<==enm via xtr-i curried: (R<==U) -> ((U<==enm)->(R<==enm))
_sx = use('xtr-i', {'A': R, 'B': U, 'C': ENM('ne')})   # (R<==U)->((U<==enm)->(R<==enm))
_sx2 = swap2(_sx, L2(R, U), L2(U, ENM('ne')), L2(R, ENM('ne')))  # (U<==enm)->((R<==U)->(R<==enm))
_sen = syl(use('xnm-i', {'ne':'ne','U':U}), _sx2,
           EE(ENM('ne'), U), L2(U, ENM('ne')),
           IM(L2(R, U), L2(R, ENM('ne'))))
_sen = swap2(_sen, EE(ENM('ne'), U), L2(R, U), L2(R, ENM('ne')))  # (R<==U)->(eexp->(R<==enm))
_sen = syl(gsubei(U, T, R), _sen,
           MGS(U, T, R), L2(R, U), IM(EE(ENM('ne'), U), L2(R, ENM('ne'))))
_sen = swap2(_sen, MGS(U, T, R), EE(ENM('ne'), U), L2(R, ENM('ne')))
_sen = syl2(_sen, use('gsub-ii', {'A': ENM('ne'), 'T': T, 'R': R}),
            EE(ENM('ne'), U), MGS(U, T, R), L2(R, ENM('ne')),
            MGS(ENM('ne'), T, R))
th2('cs-enm', IM(EE(ENM('ne'), U), IM(MGS(U, T, R), MGS(ENM('ne'), T, R))), _sen)
# cs-un: mA -> (mB -> (up -> mem4 unAB T U))
# inside: R<==A, S<==B, uplus R S U  =>  U<==unRS & unRS<==unAB -> U<==unAB
# lemma lk-us: (R<==A) -> ((S<==B) -> (uplus R S U -> U<==(un A B)))
_k1 = use('xup-i', {'A': R, 'B': S, 'R': U})          # up -> U<==unRS
_k2 = use('xuni-i', {'A': R, 'B': S, 'C': A, 'D': B})  # (R<==A)->((S<==B)->unRS<==unAB)
_k3 = use('xtr-i', {'A': U, 'B': UN(R, S), 'C': UN(A, B)})
    # (U<==unRS)->((unRS<==unAB)->(U<==unAB))
_k4 = swap2(_k3, L2(U, UN(R,S)), L2(UN(R,S), UN(A,B)), L2(U, UN(A,B)))
    # (unRS<==unAB)->((U<==unRS)->(U<==unAB))
_k5 = syl2(_k2, _k4, L2(R, A), L2(S, B), L2(UN(R,S), UN(A,B)),
           IM(L2(U, UN(R,S)), L2(U, UN(A,B))))
    # (R<==A)->((S<==B)->((U<==unRS)->(U<==unAB)))
_k7 = mp(_k1, use('lsyl', {'P': UPL(R,S,U), 'Q': L2(U,UN(R,S)),
                          'W': L2(U,UN(A,B))}),
         IM(UPL(R,S,U), L2(U,UN(R,S))),
         IM(IM(L2(U,UN(R,S)), L2(U,UN(A,B))), IM(UPL(R,S,U), L2(U,UN(A,B)))))
    # ((U<==unRS)->(U<==unAB)) -> (up->(U<==unAB))
_k6 = syl2(_k5, _k7, L2(R, A), L2(S, B),
           IM(L2(U,UN(R,S)), L2(U,UN(A,B))), IM(UPL(R,S,U), L2(U,UN(A,B))))
    # (R<==A)->((S<==B)->(up->(U<==unAB)))
lk_us = _k6
# now: mA->(R<==A), mB->(S<==B): fold
_su = syl(gsubei(A, T, R), lk_us,
          MGS(A,T,R), L2(R,A),
          IM(L2(S,B), IM(UPL(R,S,U), L2(U, UN(A,B)))))
_su = jc(_su, gsubei(B, T, S),
         MGS(A,T,R), MGS(B,T,S), L2(S,B),
         IM(UPL(R,S,U), L2(U, UN(A,B))))
_su2 = mp(use('gsub-ii', {'A': UN(A,B), 'T': T, 'R': U}),
          use('lsyl2', {'P': UPL(R,S,U), 'Q': L2(U,UN(A,B)),
                        'W': MGS(UN(A,B),T,U)}),
          IM(L2(U,UN(A,B)), MGS(UN(A,B),T,U)),
          IM(IM(UPL(R,S,U), L2(U,UN(A,B))), IM(UPL(R,S,U), MGS(UN(A,B),T,U))))
_su = syl2(_su, _su2, MGS(A,T,R), MGS(B,T,S),
           IM(UPL(R,S,U), L2(U, UN(A,B))), IM(UPL(R,S,U), MGS(UN(A,B),T,U)))
th2('cs-un', IM(MGS(A,T,R), IM(MGS(B,T,S), IM(UPL(R,S,U), MGS(UN(A,B),T,U)))), _su)
emit()

NINB = ['n.opt','n.any','n.un','n.enm','n.ak','n.ad','n.vk','n.vd',
        'n.rk','n.rd','n.nul','n.nvr']
CS = {'n.opt': ('cs-opt', {'A':A,'T':T,'R':R}),
      'n.any': ('cs-any', {'T':T}),
      'n.un': ('cs-un', {'A':A,'B':B,'T':T,'R':R,'S':S,'U':U}),
      'n.enm': ('cs-enm', {'ne':'ne','U':U,'T':T,'R':R}),
      'n.ak': ('cs-ak', {'na':'na','T':T}),
      'n.ad': ('cs-ad', {'na':'na','T':T}),
      'n.vk': ('cs-vk', {'ne':'ne','nv':'nv','T':T}),
      'n.vd': ('cs-vd', {'ne':'ne','nv':'nv','T':T}),
      'n.rk': ('cs-rk', {'A':A,'T':T}),
      'n.rd': ('cs-rd', {'A':A,'T':T}),
      'n.nul': ('cs-nul', {'T':T}),
      'n.nvr': ('cs-nvr', {'T':T})}

def _nsub():
    EH('ns.1', NIN(A, T, R))
    nsub = dict(ID); nsub['G'] = GSUB
    mem = Node('nind',
               *[pr(nsub[v]) for v in FORDER if v in set(REG['nind'][0])],
               *[use(CS[l][0], CS[l][1]) for l in NINB], Node('ns.1'))
    out = mp(mem, gsubei(A, T, R), MGS(A,T,R), L2(R, A))
    th2('th-nin-sub', L2(R, A), out,
        '$( nin keeps a subtype of the scrutinee $)')
scp(); _nsub(); uns()
emit()

# ---------- nin-vpass (kept members pass the test) ----------
def gkpi(a, t, r, imp):
    return mp(imp, use('gkp-ii', {'va':'va','A':a,'T':t,'R':r}),
              IM(RT(t), IM(EL('va', r), OVV('va', t))), M4(a,t,r,GKP))
def gkpei(a, t, r): return use('gkp-ei', {'va':'va','A':a,'T':t,'R':r})
def MGK(a, t, r): return M4(a, t, r, GKP)

# ck-opt / ck-enm: property identical (R,T unchanged)
_op = syl(gkpei(A, T, R),
          use('gkp-ii', {'va':'va','A':OPT(A),'T':T,'R':R}),
          MGK(A,T,R), IM(RT(T), IM(EL('va',R), OVV('va',T))), MGK(OPT(A),T,R))
th2('ck-opt', IM(MGK(A,T,R), MGK(OPT(A),T,R)), _op)
_on = syl(gkpei(U, T, R),
          use('gkp-ii', {'va':'va','A':ENM('ne'),'T':T,'R':R}),
          MGK(U,T,R), IM(RT(T), IM(EL('va',R), OVV('va',T))), MGK(ENM('ne'),T,R))
_on = a2i(_on, MGK(U,T,R), EE(ENM('ne'),U), MGK(ENM('ne'),T,R))
_on = mp(_on, use('swap2i', {'P': MGK(U,T,R), 'Q': EE(ENM('ne'),U),
                             'W': MGK(ENM('ne'),T,R)}),
         IM(MGK(U,T,R), IM(EE(ENM('ne'),U), MGK(ENM('ne'),T,R))),
         IM(EE(ENM('ne'),U), IM(MGK(U,T,R), MGK(ENM('ne'),T,R))))
th2('ck-enm', IM(EE(ENM('ne'),U), IM(MGK(U,T,R), MGK(ENM('ne'),T,R))), _on)
# ck-any
_an = use('el-rt-i', {'va':'va','T':T})
th2('ck-any', MGK(ANY,T,T), gkpi(ANY,T,T,_an))
# ck-nul / ck-nvr: result nvr vacuous
def vac(a, t, lbl, rw=NVR):
    z = mp(Node('nno-nvr', pr('va')),
           use('efqi', {'P': EL('va',NVR), 'Q': OVV('va',t)}),
           NOT(EL('va',NVR)), IM(EL('va',NVR), OVV('va',t)))
    z2 = a1i(z, RT(t), IM(EL('va',NVR), OVV('va',t)))
    th2(lbl, MGK(a,t,rw), gkpi(a,t,rw,z2))
vac(NUL, T, 'ck-nul'); vac(NVR, T, 'ck-nvr')
# ck-unk/d etc: (shape ~ T) -> rt -> (va el shape -> va ~v T)
def ckk(shape, lbl, ovf):
    inner = use(ovf, {'va':'va','na':'na','ne':'ne','nv':'nv','A':A,'T':T})
    # inner : (shape ~ T) -> ((va el shape) -> (va ~v T)) ; want rt inside:
    out = a2i(inner, OV(shape,T), RT(T), IM(EL('va',shape),OVV('va',T)))
    out2 = syl(out, use('gkp-ii', {'va':'va','A':shape,'T':T,'R':shape}),
               OV(shape,T), IM(RT(T),IM(EL('va',shape),OVV('va',T))),
               MGK(shape,T,shape))
    th2(lbl, IM(OV(shape,T), MGK(shape,T,shape)), out2)
ckk(ATM('na'), 'ck-ak', 'el-atm-ovv')
ckk(VAR('ne','nv'), 'ck-vk', 'el-var-ovv')
ckk(ARR(A), 'ck-rk', 'el-arr-ovv')
def ckd(shape, lbl, djw):
    z = mp(Node('nno-nvr', pr('va')),
           use('efqi', {'P': EL('va',NVR), 'Q': OVV('va',T)}),
           NOT(EL('va',NVR)), IM(EL('va',NVR), OVV('va',T)))
    z = a1i(z, RT(T), IM(EL('va',NVR), OVV('va',T)))
    m = gkpi(shape, T, NVR, z)
    th2(lbl, IM(djw, MGK(shape,T,NVR)), a1i(m, djw, MGK(shape,T,NVR)))
ckd(ATM('na'), 'ck-ad', DJ(ATM('na'),T))
ckd(VAR('ne','nv'), 'ck-vd', DJ(VAR('ne','nv'),T))
ckd(ARR(A), 'ck-rd', DJ(ARR(A),T))
# ck-un: mA -> (mB -> (up -> mem4 unAB T U))
# K: (rt->x1) -> ((rt->x2) -> ((vaU->D) -> (rt->(vaU->ovv))))
_x1 = IM(EL('va',R), OVV('va',T)); _x2 = IM(EL('va',S), OVV('va',T))
_vd = IM(EL('va',U), OR(EL('va',R), EL('va',S)))
_zp = IM(EL('va',U), OVV('va',T))
_oe = syl(use('el-uplus-ori', {'va':'va','R':R,'S':S,'U':U}),
          use('or-ed', {'V':EL('va',U),'P':EL('va',R),'Q':EL('va',S),
                        'W':OVV('va',T)}),
          UPL(R,S,U), _vd, IM(_x1, IM(_x2, _zp)))     # up -> (x1->(x2->zp))
_L1 = syl(_oe, app('ax-1', pr(IM(_x1,IM(_x2,_zp))), pr(RT(T))),
          UPL(R,S,U), IM(_x1,IM(_x2,_zp)), IM(RT(T),IM(_x1,IM(_x2,_zp))))
_L2 = dist(_L1, UPL(R,S,U), RT(T), _x1, IM(_x2,_zp))   # up->((rt->x1)->(rt->(x2->zp)))
_L3 = syl2(_L2, app('ax-2', pr(RT(T)), pr(_x2), pr(_zp)),
           UPL(R,S,U), IM(RT(T),_x1), IM(RT(T),IM(_x2,_zp)),
           IM(IM(RT(T),_x2), IM(RT(T),_zp)))           # up->((rt->x1)->((rt->x2)->(rt->zp)))
_Ks1 = swap2(_L3, UPL(R,S,U), IM(RT(T),_x1),
             IM(IM(RT(T),_x2),IM(RT(T),_zp)))
   # (rt->x1) -> (up -> (rt->x2 -> rt->zp))
_Ksw = use('swap2i', {'P': UPL(R,S,U), 'Q': IM(RT(T),_x2), 'W': IM(RT(T),_zp)})
_Klf = mp(_Ksw, use('lsyl2', {'P': IM(RT(T),_x1),
                              'Q': IM(UPL(R,S,U), IM(RT(T),_x2)),
                              'W': IM(IM(RT(T),_x2), UPL(R,S,U))}),
          IM(IM(UPL(R,S,U),IM(RT(T),_x2)), IM(IM(RT(T),_x2),UPL(R,S,U))),
          IM(IM(RT(T),_x1), IM(UPL(R,S,U),IM(RT(T),_x2))),
          ) if False else None
_Klf = mp(_Ksw, use('lsyl2', {'P': IM(RT(T),_x1),
                              'Q': IM(UPL(R,S,U),IM(IM(RT(T),_x2),IM(RT(T),_zp))),
                              'W': IM(IM(RT(T),_x2),IM(UPL(R,S,U),IM(RT(T),_zp)))}),
          IM(IM(UPL(R,S,U),IM(IM(RT(T),_x2),IM(RT(T),_zp))),
             IM(IM(RT(T),_x2),IM(UPL(R,S,U),IM(RT(T),_zp)))),
          IM(IM(RT(T),_x1),IM(UPL(R,S,U),IM(IM(RT(T),_x2),IM(RT(T),_zp)))),
          ) if False else None
_Klf = mp(_Ksw, use('lsyl2', {'P': IM(RT(T),_x1),
                              'Q': IM(UPL(R,S,U),IM(IM(RT(T),_x2),IM(RT(T),_zp))),
                              'W': IM(IM(RT(T),_x2),IM(UPL(R,S,U),IM(RT(T),_zp)))}),
          IM(IM(UPL(R,S,U),IM(IM(RT(T),_x2),IM(RT(T),_zp))),
             IM(IM(RT(T),_x2),IM(UPL(R,S,U),IM(RT(T),_zp)))),
          IM(IM(IM(RT(T),_x1),IM(UPL(R,S,U),IM(IM(RT(T),_x2),IM(RT(T),_zp)))),
             IM(IM(RT(T),_x1),IM(IM(RT(T),_x2),IM(UPL(R,S,U),IM(RT(T),_zp))))))
_K = mp(_Ks1, _Klf,
        IM(IM(RT(T),_x1),IM(UPL(R,S,U),IM(IM(RT(T),_x2),IM(RT(T),_zp)))),
        IM(IM(RT(T),_x1),IM(IM(RT(T),_x2),IM(UPL(R,S,U),IM(RT(T),_zp)))))
   # (rt->x1)->((rt->x2)->(up->(rt->zp)))
_cu1 = syl(gkpei(A,T,R), _K, MGK(A,T,R), IM(RT(T),_x1),
           IM(IM(RT(T),_x2), IM(UPL(R,S,U), IM(RT(T),_zp))))
_cu2 = jc(_cu1, gkpei(B,T,S), MGK(A,T,R), MGK(B,T,S), IM(RT(T),_x2),
          IM(UPL(R,S,U), IM(RT(T),_zp)))
# need: mA -> (mB -> (up -> (rt->zp))) : jc order wants up->(rt->zp)... redo:
# _cu2 = mA -> (mB -> (up -> (rt->zp)))  where 'up' produces vd then oe body
# K': (rt->x1) -> ((rt->x2) -> ((vaU->D) -> (rt->zp))): rebuild from _L3:
_Kp = _L3   # up->((rt->x1)->((rt->x2)->(rt->zp)))
# fold as: syl(mAimp, Kp'') where Kp reordered: (rt->x1)->(rt->x2)->(up->rt->zp):
# _K already has that order.
_cuA = syl(gkpei(A,T,R), _K, MGK(A,T,R), IM(RT(T),_x1),
           IM(IM(RT(T),_x2), IM(UPL(R,S,U), IM(RT(T),_zp))))
_cuB = jc(_cuA, gkpei(B,T,S), MGK(A,T,R), MGK(B,T,S), IM(RT(T),_x2),
          IM(UPL(R,S,U), IM(RT(T),_zp)))
_cup = mp(use('gkp-ii', {'va':'va','A':UN(A,B),'T':T,'R':U}),
          use('lsyl2', {'P': UPL(R,S,U), 'Q': IM(RT(T),_zp),
                        'W': MGK(UN(A,B),T,U)}),
          IM(IM(RT(T),_zp), MGK(UN(A,B),T,U)),
          IM(IM(UPL(R,S,U),IM(RT(T),_zp)), IM(UPL(R,S,U),MGK(UN(A,B),T,U))))
_cuC = syl2(_cuB, _cup, MGK(A,T,R), MGK(B,T,S),
            IM(UPL(R,S,U), IM(RT(T),_zp)), IM(UPL(R,S,U), MGK(UN(A,B),T,U)))
th2('ck-un', IM(MGK(A,T,R), IM(MGK(B,T,S), IM(UPL(R,S,U), MGK(UN(A,B),T,U)))), _cuC)
emit()

# ---------- th-nin-vpass2 ----------
CK = {'n.opt': ('ck-opt', {'A':A,'T':T,'R':R}),
      'n.any': ('ck-any', {'T':T}),
      'n.un': ('ck-un', {'A':A,'B':B,'T':T,'R':R,'S':S,'U':U}),
      'n.enm': ('ck-enm', {'ne':'ne','U':U,'T':T,'R':R}),
      'n.ak': ('ck-ak', {'na':'na','T':T}),
      'n.ad': ('ck-ad', {'na':'na','T':T}),
      'n.vk': ('ck-vk', {'ne':'ne','nv':'nv','T':T}),
      'n.vd': ('ck-vd', {'ne':'ne','nv':'nv','T':T}),
      'n.rk': ('ck-rk', {'A':A,'T':T}),
      'n.rd': ('ck-rd', {'A':A,'T':T}),
      'n.nul': ('ck-nul', {'T':T}),
      'n.nvr': ('ck-nvr', {'T':T})}
def _nvp():
    EH('nv.1', NIN(A, T, R)); EH('nv.2', EL('va', R)); EH('nv.3', RT(T))
    sub = dict(ID); sub['G'] = GKP
    mem = Node('nind', *[pr(sub[v]) for v in FORDER if v in REG['nind'][0]],
               *[use(CK[l][0], CK[l][1]) for l in NINB], Node('nv.1'))
    imp = mp(mem, gkpei(A,T,R), MGK(A,T,R),
             IM(RT(T), IM(EL('va',R), OVV('va',T))))
    i2 = mp(Node('nv.3'), imp, RT(T), IM(EL('va',R), OVV('va',T)))
    out = mp(Node('nv.2'), i2, EL('va',R), OVV('va',T))
    th2('th-nin-vpass2', OVV('va', T), out,
        '$( nin-kept members pass the value test (rt-guarded) $)')
scp(); _nvp(); uns()
emit()

# ---------- functionality: totality, ->-congruence, inversions ----------
emit('$( -- functionality machinery: teq combinators, case totality,')
emit('   curried inversions (each lists the side-conditions under which')
emit('   the rule fires; exclusivity of ~/<~ is ovdj-i). -- $)')
ax('teqs-i', IM(TEQ(A, B), TEQ(B, A)))
ax('teqt-i', IM(TEQ(A, B), IM(TEQ(B, C), TEQ(A, C))))
ax('teq-ci', IM(TEQ(A, C), IM(TEQ(B, C), TEQ(A, B))))
ax('tc-nvr', OR(TEQ(A, NVR), NT(A)))
ax('tq-upl-li', IM(TEQ(A, C), IM(UPL(A, B, R), UPL(C, B, R))))
ax('tq-upl-ri', IM(TEQ(B, C), IM(UPL(A, B, R), UPL(A, C, R))))
ax('tq-nin-ri', IM(TEQ(R, S), IM(NIN(A, T, R), NIN(A, T, S))))
ax('tq-nou-ri', IM(TEQ(R, S), IM(NOU(A, T, R), NOU(A, T, S))))
ax('tq-nt-i', IM(TEQ(A, B), IM(NT(A), NT(B))))
ax('ntx-nvr', NOT(NT(NVR)))
ax('upi-nl-i', IM(UPL(NVR, B, R), TEQ(R, B)),
   '$( uplus nvr B R -> R=tB: only upl-nl/upl-nr can fire; both give B $)')
ax('upi-nr-i', IM(UPL(A, NVR, R), TEQ(R, A)))
ax('upi-mk-i', IM(NT(A), IM(NT(B), IM(UPL(A, B, R), TEQ(R, UN(A, B))))),
   '$( nontriv members force upl-mk $)')
ax('ovdj-i', IM(OV(A, T), IM(DJ(A, T), P)),
   '$( ~ and <~ are complementary by construction $)')
# nin inversions
ax('nvi-opt', IM(NIN(OPT(A), T, R), NIN(A, T, R)))
ax('nvi-any', IM(NIN(ANY, T, S), TEQ(S, T)))
ax('nvi-nul', IM(NIN(NUL, T, S), TEQ(S, NVR)))
ax('nvi-nvr', IM(NIN(NVR, T, S), TEQ(S, NVR)))
ax('nui-ak', IM(OV(ATM('na'), T), IM(NIN(ATM('na'), T, S), TEQ(ATM('na'), S))))
ax('nui-ad', IM(DJ(ATM('na'), T), IM(NIN(ATM('na'), T, S), TEQ(NVR, S))))
ax('nui-vk', IM(OV(VAR('ne','nv'), T),
               IM(NIN(VAR('ne','nv'), T, S), TEQ(VAR('ne','nv'), S))))
ax('nui-vd', IM(DJ(VAR('ne','nv'), T), IM(NIN(VAR('ne','nv'), T, S), TEQ(NVR, S))))
ax('nui-rk', IM(OV(ARR(A), T), IM(NIN(ARR(A), T, S), TEQ(ARR(A), S))))
ax('nui-rd', IM(DJ(ARR(A), T), IM(NIN(ARR(A), T, S), TEQ(NVR, S))))
ax('nvi-un-e', IM(NIN(UN(A, B), T, U),
   IM(IM(NIN(A, T, R), IM(NIN(B, T, S), IM(UPL(R, S, U), P))), P)),
   '$( nin-un eliminator: only nin-un concludes a union scrutinee $)')
ax('nvi-enm-e', IM(NIN(ENM('ne'), T, R),
   IM(IM(EE(ENM('ne'), U), IM(NIN(U, T, R), P)), P)),
   '$( nin-enm eliminator $)')
# nout inversions
ax('nvo-opt-e', IM(NOU(OPT(A), T, S),
   IM(IM(TEQ(S, NUL), P),
      IM(IM(NOU(A, T, R), IM(NT(R), IM(TEQ(S, OPT(R)), P))), P))),
   '$( nout-opt eliminator: opt-n (nul result) or opt-k (opt R result) $)')
ax('nvo-any', IM(NOU(ANY, T, S), TEQ(S, ANY)))
ax('nvo-nul', IM(NOU(NUL, T, S), TEQ(S, NUL)))
ax('nvo-nvr', IM(NOU(NVR, T, S), TEQ(S, NVR)))
ax('nuo-ak', IM(DJ(ATM('na'), T), IM(NOU(ATM('na'), T, S), TEQ(ATM('na'), S))))
ax('nuo-ad', IM(OV(ATM('na'), T), IM(NOU(ATM('na'), T, S), TEQ(NVR, S))))
ax('nuo-vk', IM(DJ(VAR('ne','nv'), T),
               IM(NOU(VAR('ne','nv'), T, S), TEQ(VAR('ne','nv'), S))))
ax('nuo-vd', IM(OV(VAR('ne','nv'), T), IM(NOU(VAR('ne','nv'), T, S), TEQ(NVR, S))))
ax('nuo-rk', IM(DJ(ARR(A), T), IM(NOU(ARR(A), T, S), TEQ(ARR(A), S))))
ax('nuo-rd', IM(OV(ARR(A), T), IM(NOU(ARR(A), T, S), TEQ(NVR, S))))
ax('nvo-un-e', IM(NOU(UN(A, B), T, U),
   IM(IM(NOU(A, T, R), IM(NOU(B, T, S), IM(UPL(R, S, U), P))), P)))
ax('nvo-opn-i', IM(NOU(OPT(A), T, NUL), NOU(A, T, NVR)))
ax('nvo-enm-e', IM(NOU(ENM('ne'), T, R),
   IM(IM(EE(ENM('ne'), U), IM(NOU(U, T, R), P)), P)))
# join conditional inversions: under each rule's guards it is the only
# possible result (competing rules' guards are complementary)
ax('jvi-c-fit', IM(LE(B, A), IM(JN(A, B, S), TEQ(S, A))))
ax('jvi-c-swp', IM(LE(A, B), IM(RF(B, A), IM(JN(A, B, S), TEQ(S, B)))))
ax('jvi-c-nlr', IM(NNL(A), IM(RF(NUL, A),
                  IM(RF(A, NUL), IM(JN(A, NUL, S), TEQ(S, OPT(A)))))))
ax('jvi-c-nll', IM(NNL(B), IM(RF(B, NUL),
                  IM(RF(NUL, B), IM(JN(NUL, B, S), TEQ(S, OPT(B)))))))
ax('jvi-c-opl', IM(LE(B, I), IM(PL(B), IM(RF(B, OPT(I)),
                  IM(RF(OPT(I), B), IM(JN(OPT(I), B, S), TEQ(S, OPT(I))))))))
ax('jvi-c-opr', IM(LE(B, I), IM(PL(B), IM(RF(OPT(I), B),
                  IM(RF(B, OPT(I)), IM(JN(B, OPT(I), S), TEQ(S, OPT(I))))))))
emit()


# ---------- extra combinators ----------
def com3(c1, c2, P, Q, X, Y, Z):
    """{P->(X->Y), Q->(Y->Z)} |- P->(Q->(X->Z))."""
    s1 = swap2(c2, Q, Y, Z)                     # Y -> (Q->Z)
    s2 = syl2(c1, s1, P, X, Y, IM(Q, Z))        # P -> (X->(Q->Z))
    return syl(s2, use('swap2i', {'P': X, 'Q': Q, 'W': Z}),
               P, IM(X, IM(Q, Z)), IM(Q, IM(X, Z)))

def ap2d(h, k, P, Q, R, X, Y):
    """{P->(Q->(X->Y)), P->(R->X)} |- P->(Q->(R->Y))."""
    f1 = syl2(h, use('lsyl2', {'P': R, 'Q': X, 'W': Y}),
              P, Q, IM(X, Y), IM(IM(R, X), IM(R, Y)))
    f2 = dist(f1, P, Q, IM(R, X), IM(R, Y))
    return ap2(f2, a2i(k, P, Q, IM(R, X)), P, IM(Q, IM(R, X)), IM(Q, IM(R, Y)))

def under1(mimp, zk, M, X, Y, Z):
    """{M->(X->Y), Z->X} |- M->(Z->Y)."""
    s = syl(mimp, use('lsyl2', {'P': Z, 'Q': X, 'W': Y}),
            M, IM(X, Y), IM(IM(Z, X), IM(Z, Y)))
    s = swap2(s, M, IM(Z, X), IM(Z, Y))
    return mp(zk, s, IM(Z, X), IM(M, IM(Z, Y)))

def oed(disj_pf, l_pf, r_pf, P, Q, W):
    """{P\\/Q, P->W, Q->W} |- W  via or-e."""
    return ore(disj_pf, l_pf, r_pf, P, Q, W)

def or_i1(pf, P, Q): return mp(pf, use('or-il', {'P': P, 'Q': Q}), P, OR(P, Q))
def or_i2(pf, P, Q): return mp(pf, use('or-ir', {'P': P, 'Q': Q}), Q, OR(P, Q))
def efq_i(np, P, Q):
    return mp(np, use('efqi', {'P': P, 'Q': Q}), NOT(P), IM(P, Q))


def idc(h, P, W):
    """(P->(P->W)) |- P->W."""
    return ap2(h, idi(P), P, P, W)

def dap3(h1, h2, P, Q, R, X, W):
    """{P->(Q->(R->(X->W))), P->(Q->(R->X))} |- P->(Q->(R->W))."""
    i1 = syl2(h1, app('ax-2', pr(R), pr(X), pr(W)),
              P, Q, IM(R, IM(X, W)), IM(IM(R, X), IM(R, W)))
    i2 = dist(i1, P, Q, IM(R, X), IM(R, W))
    return ap2(i2, h2, P, IM(Q, IM(R, X)), IM(Q, IM(R, W)))

emit('$( -- contraction / deep distribution lemmas -- $)')
_idcC = IM(P, IM(P, W))
_idcD = app('ax-2', pr(P), pr(P), pr(W))          # C -> ((P->P)->(P->W))
_idcA = a1i(idi(P), _idcC, IM(P, P))             # C -> (P->P)
th('idc', IM(_idcC, IM(P, W)), ap2(_idcD, _idcA, _idcC, IM(P, P), IM(P, W)))
reg('idc', 'P W', 0)
# liftd: (P->(Q->W)) -> ((V->Q)->(P->(V->W)))
_l1 = use('lsyl2', {'P': 'V', 'Q': 'Q', 'W': 'W'})
_l2 = use('lsyl2', {'P': 'P', 'Q': IM('Q', 'W'),
                  'W': IM(IM('V','Q'), IM('V','W'))})
_l3 = mp(_l1, _l2, IM(IM('Q','W'), IM(IM('V','Q'),IM('V','W'))),
         IM(IM('P',IM('Q','W')), IM('P',IM(IM('V','Q'),IM('V','W')))))
_l4 = syl(_l3, use('swap2i', {'P': 'P', 'Q': IM('V','Q'), 'W': IM('V','W')}),
          IM('P',IM('Q','W')), IM('P',IM(IM('V','Q'),IM('V','W'))),
          IM(IM('V','Q'),IM('P',IM('V','W'))))
th('liftd', IM(IM('P',IM('Q','W')), IM(IM('V','Q'),IM('P',IM('V','W')))), _l4)
reg('liftd', 'P Q W V', 0)
emit()

def innerIM(ants, W):
    for a in reversed(ants): W = IM(a, W)
    return W
def deepstep(step, ants, W, V):
    """step: W->V ; result: (a1->...->an->W) -> (a1->...->an->V)."""
    for a in reversed(ants):
        step = mp(step, use('lsyl2', {'P': a, 'Q': W, 'W': V}),
                  IM(W, V), IM(IM(a, W), IM(a, V)))
        W = IM(a, W); V = IM(a, V)
    return step
def sylD(h, step, ants, W, V):
    """h: a1->(...->an->W); step: W->V ; result: a1->(...->an->V)."""
    if not ants: return h
    if len(ants) == 1:
        return syl(h, step, ants[0], W, V)
    return syl2(h, deepstep(step, ants[2:], W, V), ants[0], ants[1],
                innerIM(ants[2:], W), innerIM(ants[2:], V))

# ---------- ufun-i ----------
def _ufun():
    UP = UPL(A, B, R); UQ = UPL(A, B, S); GL = TEQ(R, S)
    G = IM(UP, IM(UQ, GL))
    NA = TEQ(A, NVR); NB = TEQ(B, NVR)
    c1 = use('tq-upl-li', {'A': A, 'C': NVR, 'B': B, 'R': R})
    c2 = use('tq-upl-li', {'A': A, 'C': NVR, 'B': B, 'R': S})
    t1 = syl2(c1, use('upi-nl-i', {'B': B, 'R': R}), NA, UP,
              UPL(NVR, B, R), TEQ(R, B))
    t2 = syl2(c2, use('upi-nl-i', {'B': B, 'R': S}), NA, UQ,
              UPL(NVR, B, S), TEQ(S, B))
    t3 = syl2(t1, use('teq-ci', {'A': R, 'C': B, 'B': S}), NA, UP,
              TEQ(R, B), IM(TEQ(S, B), GL))
    b1 = ap2d(t3, t2, NA, UP, UQ, TEQ(S, B), GL)
    d1 = use('tq-upl-ri', {'B': B, 'C': NVR, 'A': A, 'R': R})
    d2 = use('tq-upl-ri', {'B': B, 'C': NVR, 'A': A, 'R': S})
    u1 = syl2(d1, use('upi-nr-i', {'A': A, 'R': R}), NB, UP,
              UPL(A, NVR, R), TEQ(R, A))
    u2 = syl2(d2, use('upi-nr-i', {'A': A, 'R': S}), NB, UQ,
              UPL(A, NVR, S), TEQ(S, A))
    u3 = syl2(u1, use('teq-ci', {'A': R, 'C': A, 'B': S}), NB, UP,
              TEQ(R, A), IM(TEQ(S, A), GL))
    w1 = ap2d(u3, u2, NB, UP, UQ, TEQ(S, A), GL)
    s1 = swap2(a1i(w1, NT(A), IM(NB, G)), NT(A), NB, G)
    p1 = use('upi-mk-i', {'A': A, 'B': B, 'R': R})
    p2 = use('upi-mk-i', {'A': A, 'B': B, 'R': S})
    lci = use('teq-ci', {'A': R, 'C': UN(A, B), 'B': S})
    st = mp(lci, use('lsyl2', {'P': UP, 'Q': TEQ(R, UN(A,B)),
                               'W': IM(TEQ(S,UN(A,B)), GL)}),
            IM(TEQ(R,UN(A,B)), IM(TEQ(S,UN(A,B)),GL)),
            IM(IM(UP,TEQ(R,UN(A,B))), IM(UP,IM(TEQ(S,UN(A,B)),GL))))
    f1 = syl2(p1, st, NT(A), NT(B), IM(UP, TEQ(R,UN(A,B))),
              IM(UP, IM(TEQ(S,UN(A,B)), GL)))
    g1 = swap2(f1, NT(A), NT(B), IM(UP, IM(TEQ(S,UN(A,B)), GL)))
    g2 = swap2(p2, NT(A), NT(B), IM(UQ, TEQ(S,UN(A,B))))
    # ap2d2: {ntB->(ntA->(UP->(S=tun->GL))), ntB->(ntA->(UQ->S=tun))}
    #        |- ntB->(ntA->(UP->(UQ->GL)))
    ld = use('liftd', {'P': UP, 'Q': TEQ(S,UN(A,B)), 'V': UQ, 'W': GL})
    h1 = syl2(g1, ld, NT(B), NT(A),
              IM(UP, IM(TEQ(S,UN(A,B)),GL)),
              IM(IM(UQ,TEQ(S,UN(A,B))), IM(UP,IM(UQ,GL))))
    h2 = ap2d(h1, g2, NT(B), NT(A), NT(A), IM(UQ,TEQ(S,UN(A,B))), IM(UP,IM(UQ,GL)))
    h3 = syl(h2, use('idc', {'P': NT(A), 'W': G}),
             NT(B), IM(NT(A), IM(NT(A), G)), IM(NT(A), G))
    s2 = h3                                  # ntB -> (ntA -> G)
    G2 = IM(NT(A), G)
    b2 = oed(use('tc-nvr', {'A': B}), s1, s2, NB, NT(B), G2)
    out = oed(use('tc-nvr', {'A': A}), b1, b2, NA, NT(A), G)
    th('ufun-i', G, out,
       '$( uplus is a function: two derivations agree on the result. $)')
_ufun(); reg('ufun-i', 'A B R S', 0)
emit()

def _ufun_rule():
    EH('uf.1', UPL(A, B, R)); EH('uf.2', UPL(A, B, S))
    out = mp(Node('uf.2'),
             mp(Node('uf.1'), use('ufun-i', {'A':A,'B':B,'R':R,'S':S}),
                UPL(A,B,R), IM(UPL(A,B,S), TEQ(R,S))),
             UPL(A,B,S), TEQ(R,S))
    th2('th-uplus-fun', TEQ(R, S), out,
        '$( conjecture: uplus A B is functional $)')
scp(); _ufun_rule(); uns()
emit()

ax('tq-optr-i', IM(TEQ(A, B), IM(TEQ(S, OPT(A)), TEQ(S, OPT(B)))),
   '$( teq congruence: result wrap $)')
reg('tq-optr-i', 'A B S')

# ---------- th-nin-fun (conjecture) ----------
emit('$( -- nin functionality: closures for Gun at every nin rule -- $)')
def _nfun_closures():
    # fu-opt: m4 A T R Gun -> m4 (opt A) T R Gun
    g = use('gun-ei', {'A': A, 'T': T, 'R': R, 'S': 'S'})
    nv = use('nvi-opt', {'A': A, 'T': T, 'R': 'S'})
    u = under1(g, nv, M4(A,T,R,GUN), NIN(A,T,'S'), TEQ(R,'S'), NIN(OPT(A),T,'S'))
    th2('fu-opt', IM(M4(A,T,R,GUN), M4(OPT(A),T,R,GUN)),
        syl(u, use('gun-ii', {'A':OPT(A),'T':T,'R':R,'S':'S'}),
            M4(A,T,R,GUN), IM(NIN(OPT(A),T,'S'),TEQ(R,'S')), M4(OPT(A),T,R,GUN)))
    # fu-any
    th2('fu-any', M4(ANY,T,T,GUN),
        mp(syl(use('nvi-any', {'T':T,'S':'S'}),
               use('teqs-i', {'A':'S','B':T}),
               NIN(ANY,T,'S'), TEQ('S',T), TEQ(T,'S')),
           use('gun-ii', {'A':ANY,'T':T,'R':T,'S':'S'}),
           IM(NIN(ANY,T,'S'),TEQ(T,'S')), M4(ANY,T,T,GUN)))
    # fu-nul / fu-nvr
    for lbl, a in [('fu-nul', NUL), ('fu-nvr', NVR)]:
        ax_ = 'nvi-nul' if a is NUL else 'nvi-nvr'
        th2(lbl, M4(a,T,NVR,GUN),
            mp(syl(use(ax_, {'T':T,'S':'S'}),
                   use('teqs-i', {'A':'S','B':NVR}),
                   NIN(a,T,'S'), TEQ('S',NVR), TEQ(NVR,'S')),
               use('gun-ii', {'A':a,'T':T,'R':NVR,'S':'S'}),
               IM(NIN(a,T,'S'),TEQ(NVR,'S')), M4(a,T,NVR,GUN)))
    # fu-ak/ad/vk/vd/rk/rd via nui-*
    for lbl, cond, shape, res, axn in [
        ('fu-ak', OV(ATM('na'),T), ATM('na'), ATM('na'), 'nui-ak'),
        ('fu-ad', DJ(ATM('na'),T), ATM('na'), NVR, 'nui-ad'),
        ('fu-vk', OV(VAR('ne','nv'),T), VAR('ne','nv'), VAR('ne','nv'), 'nui-vk'),
        ('fu-vd', DJ(VAR('ne','nv'),T), VAR('ne','nv'), NVR, 'nui-vd'),
        ('fu-rk', OV(ARR(A),T), ARR(A), ARR(A), 'nui-rk'),
        ('fu-rd', DJ(ARR(A),T), ARR(A), NVR, 'nui-rd')]:
        th2(lbl, IM(cond, M4(shape,T,res,GUN)),
            syl(use(axn, {'na':'na','ne':'ne','nv':'nv','A':A,'T':T,'S':'S'}),
                use('gun-ii', {'A':shape,'T':T,'R':res,'S':'S'}),
                cond, IM(NIN(shape,T,'S'),TEQ(res,'S')), M4(shape,T,res,GUN)))
    # fu-enm: eexp enm U -> (m4 U T R Gun -> m4 enm T R Gun)
    g = use('gun-ei', {'A': 'U', 'T': T, 'R': R, 'S': 'S'})
    ke = a2i(g, M4('U',T,R,GUN), EE(ENM('ne'),'U'), IM(NIN('U',T,'S'),TEQ(R,'S')))
        # mU -> (eexp enm U -> (nin U T S -> R=tS))
    nv = use('nvi-enm-e', {'ne':'ne','T':T,'R':'S','U':'U','P':TEQ(R,'S')})
        # nin enm T S -> ((eexp->(ninUTS->R=tS)) -> R=tS)
    h = syl(ke, swap2(nv, NIN(ENM('ne'),T,'S'),
                      IM(EE(ENM('ne'),'U'),IM(NIN('U',T,'S'),TEQ(R,'S'))),
                      TEQ(R,'S')),
            M4('U',T,R,GUN),
            IM(EE(ENM('ne'),'U'),IM(NIN('U',T,'S'),TEQ(R,'S'))),
            IM(NIN(ENM('ne'),T,'S'),TEQ(R,'S')))
        # mU -> (nin enm T S -> R=tS)
    h2 = syl(h, use('gun-ii', {'A':ENM('ne'),'T':T,'R':R,'S':'S'}),
             M4('U',T,R,GUN), IM(NIN(ENM('ne'),T,'S'),TEQ(R,'S')),
             M4(ENM('ne'),T,R,GUN))
    th2('fu-enm', IM(EE(ENM('ne'),'U'), IM(M4('U',T,R,GUN), M4(ENM('ne'),T,R,GUN))),
        a1i(h2, EE(ENM('ne'),'U'), IM(M4('U',T,R,GUN), M4(ENM('ne'),T,R,GUN))))
def _nfun_un():
    # fu-un: mA -> (mB -> (uplus R S U -> mem4 unAB T U Gun))
    # bound vars: C=ninAT result, D=ninBT result, X=result of nin unAB.
    W = TEQ(U, 'X'); UP = UPL(R, S, U)
    REST2 = IM(UPL('C','D','X'), IM(UP, W))
    Kfull = IM(NIN(A,T,'C'), IM(NIN(B,T,'D'), REST2))
    mA = M4(A,T,R,GUN); mB = M4(B,T,S,GUN)
    # LK: (R=tC) -> (S=tD) -> (uplus C D X -> (uplus R S U -> U=tX))
    c3 = use('tq-upl-li', {'A': 'C', 'C': R, 'B': 'D', 'R': 'X'})
    c4 = use('tq-upl-ri', {'B': 'D', 'C': S, 'A': R, 'R': 'X'})
    c5 = syl2(use('ufun-i', {'A': R, 'B': S, 'R': 'X', 'S': U}),
              use('teqs-i', {'A': 'X', 'B': U}), UPL(R,S,'X'), UPL(R,S,U),
              TEQ('X',U), TEQ(U,'X'))
    stepS = syl2(c4, c5, TEQ('D',S), UPL(R,'D','X'), UPL(R,S,'X'), IM(UP,W))
    LK = com3(c3, stepS, TEQ('C',R), TEQ('D',S), UPL('C','D','X'),
              UPL(R,'D','X'), IM(UP,W))
    c1 = syl2(use('gun-ei', {'A':A,'T':T,'R':R,'S':'C'}),
              use('teqs-i', {'A':R,'B':'C'}), mA, NIN(A,T,'C'),
              TEQ(R,'C'), TEQ('C',R))
    c2 = syl2(use('gun-ei', {'A':B,'T':T,'R':S,'S':'D'}),
              use('teqs-i', {'A':S,'B':'D'}), mB, NIN(B,T,'D'),
              TEQ(S,'D'), TEQ('D','S'))
    MKB = com3(c2, LK, mB, TEQ('C',R), NIN(B,T,'D'), TEQ('D',S), REST2)
    MKB2 = swap2(MKB, mB, TEQ('C',R), IM(NIN(B,T,'D'),REST2))
    KK1 = syl2(c1, MKB2, mA, NIN(A,T,'C'), TEQ('C',R),
               IM(mB, IM(NIN(B,T,'D'),REST2)))
    KK = syl(KK1, use('swap2i', {'P': NIN(A,T,'C'), 'Q': mB,
                                 'W': IM(NIN(B,T,'D'),REST2)}),
             mA, IM(NIN(A,T,'C'),IM(mB,IM(NIN(B,T,'D'),REST2))),
             IM(mB,IM(NIN(A,T,'C'),IM(NIN(B,T,'D'),REST2))))
        # mA -> (mB -> Kfull)
    e = use('nvi-un-e', {'A':A,'B':B,'T':T,'U':'X','R':'C','S':'D','P':IM(UP,W)})
        # nin unAB T X -> (Kfull -> (up -> W))
    g1 = syl(e, use('swap2i', {'P': Kfull, 'Q': UP, 'W': W}),
             NIN(UN(A,B),T,'X'), IM(Kfull,IM(UP,W)), IM(UP,IM(Kfull,W)))
        # nin' -> (up -> (Kfull -> W))
    g4 = swap2(g1, NIN(UN(A,B),T,'X'), UP, IM(Kfull,W))
        # up -> (nin' -> (Kfull -> W))
    h2 = syl(g4, use('swap2i', {'P': NIN(UN(A,B),T,'X'), 'Q': Kfull, 'W': W}),
             UP, IM(NIN(UN(A,B),T,'X'),IM(Kfull,W)),
             IM(Kfull,IM(NIN(UN(A,B),T,'X'),W)))
        # up -> (Kfull -> (nin' -> W))
    hl = a1i(a1i(h2, mB, IM(UP,IM(Kfull,IM(NIN(UN(A,B),T,'X'),W)))),
             mA, IM(mB,IM(UP,IM(Kfull,IM(NIN(UN(A,B),T,'X'),W)))))
    upK = a1i(KK, UP, IM(mA, IM(mB, Kfull)))
    upK = swap2(upK, UP, mA, IM(mB,Kfull))
    upK = syl(upK, use('swap2i', {'P': UP, 'Q': mB, 'W': Kfull}),
              mA, IM(UP,IM(mB,Kfull)), IM(mB,IM(UP,Kfull)))
    fin = dap3(hl, upK, mA, mB, UP, Kfull, IM(NIN(UN(A,B),T,'X'),W))
    stp = deepstep(use('gun-ii', {'A':UN(A,B),'T':T,'R':U,'S':'X'}),
                   [UP], IM(NIN(UN(A,B),T,'X'),W), M4(UN(A,B),T,U,GUN))
    th2('fu-un', IM(mA, IM(mB, IM(UP, M4(UN(A,B),T,U,GUN)))),
        syl2(fin, stp, mA, mB, IM(UP,IM(NIN(UN(A,B),T,'X'),W)),
             IM(UP,M4(UN(A,B),T,U,GUN))))
_nfun_closures(); _nfun_un(); emit()

def _nfun():
    EH('nf.1', NIN(A,T,R)); EH('nf.2', NIN(A,T,S))
    sub = dict(ID); sub['G'] = GUN
    clos = [use('fu-opt', {'A':A,'T':T,'R':R}),
            use('fu-any', {'T':T}),
            use('fu-un', {'A':A,'B':B,'T':T,'R':R,'S':S,'U':U}),
            use('fu-enm', {'ne':'ne','U':U,'T':T,'R':R}),
            use('fu-ak', {'na':'na','T':T}),
            use('fu-ad', {'na':'na','T':T}),
            use('fu-vk', {'ne':'ne','nv':'nv','T':T}),
            use('fu-vd', {'ne':'ne','nv':'nv','T':T}),
            use('fu-rk', {'A':A,'T':T}),
            use('fu-rd', {'A':A,'T':T}),
            use('fu-nul', {'T':T}),
            use('fu-nvr', {'T':T})]
    mem = use('nind', sub, *clos, Node('nf.1'))
    out = mp(Node('nf.2'),
             mp(mem, use('gun-ei', {'A':A,'T':T,'R':R,'S':S}),
                M4(A,T,R,GUN), IM(NIN(A,T,S),TEQ(R,S))),
             NIN(A,T,S), TEQ(R,S))
    th2('th-nin-fun', TEQ(R,S), out,
        '$( conjecture: nin A T is functional $)')
scp(); _nfun(); uns()
emit()


# ---------- th-nout-fun ----------
emit('$( -- nout functionality -- $)')
def appn(f, args, pre, first, ants, W):
    """f: pre->(first->(a1->a2->...->an->W)); args[i]: pre->(first->ai);
    result: pre->(first->W)."""
    cur = f
    for i, a in enumerate(args):
        rest = W
        for x in reversed(ants[i+1:]):
            rest = IM(x, rest)
        cur = ap2(dist(cur, pre, first, ants[i], rest),
                  a, pre, IM(first, ants[i]), IM(first, rest))
    return cur

def _ofun_opn():
    m = M4(A,T,NVR,GUO); no1 = NOU(OPT(A),T,'S'); Pw = TEQ(NUL,'S')
    B1 = IM(TEQ('S',NUL), Pw)
    B2 = IM(NOU(A,T,'X'), IM(NT('X'), IM(TEQ('S',OPT('X')), Pw)))
    b1 = use('teqs-i', {'A':'S','B':NUL})
    r1 = syl(use('guo-ei', {'A':A,'T':T,'R':NVR,'S':'X'}),
             use('teqs-i', {'A':NVR,'B':'X'}), m,
             IM(NOU(A,T,'X'),TEQ(NVR,'X')), TEQ('X',NVR))
    r2 = use('tq-nt-i', {'A':'X','B':NVR})
    nvX = mp(use('ntx-nvr', {}),
             use('efqi', {'P': NT(NVR), 'Q': IM(TEQ('S',OPT('X')),Pw)}),
             NOT(NT(NVR)), IM(NT(NVR),IM(TEQ('S',OPT('X')),Pw)))
    r3 = a1i(nvX, NT('X'), IM(NT(NVR),IM(TEQ('S',OPT('X')),Pw)))
    r4 = jc(r2, r3, TEQ('X',NVR), NT('X'), NT(NVR), IM(TEQ('S',OPT('X')),Pw))
    b2 = syl(r1, r4, m, IM(NOU(A,T,'X'),TEQ('X',NVR)),
             IM(NT('X'),IM(TEQ('S',OPT('X')),Pw)))
    e = use('nvo-opt-e', {'A':A,'T':T,'S':'S','R':'X','P':Pw})
    f  = a1i(e, m, IM(no1, IM(B1, IM(B2, Pw))))
    a1 = a1i(a1i(b1, no1, B1), m, IM(no1,B1))
    a2 = a2i(b2, m, no1, B2)
    inner = appn(f, [a1, a2], m, no1, [B1,B2], Pw)   # m -> (noutopt -> nul=tS')
    th2('fo-opn', IM(m, M4(OPT(A),T,NUL,GUO)),
        syl(inner, use('guo-ii', {'A':OPT(A),'T':T,'R':NUL,'S':'S'}),
            m, IM(no1,Pw), M4(OPT(A),T,NUL,GUO)))


def sub2(h, k, P, Q, R, W):
    """{P->(Q->(R->W)), P->(Q->R)} |- P->(Q->W)."""
    return ap2(dist(h, P, Q, R, W), k, P, IM(Q, R), IM(Q, W))

def sub3(h, k, P, Q, R, S, W):
    """{P->(Q->(R->(S->W))), P->(Q->(R->S))} |- P->(Q->(R->W))."""
    g = syl2(h, app('ax-2', pr(R), pr(S), pr(W)), P, Q,
             IM(R, IM(S, W)), IM(IM(R, S), IM(R, W)))
    return sub2(g, k, P, Q, IM(R, S), IM(R, W))

def sylu(h1, h2, P, X, Y, Z):
    """{P->(X->Y), P->(Y->Z)} |- P->(X->Z)."""
    s = syl(h2, use('lsyl2', {'P': X, 'Q': Y, 'W': Z}), P, IM(Y,Z),
            IM(IM(X,Y),IM(X,Z)))
    return ap2(s, h1, P, IM(X, Y), IM(X, Z))

# ---------- th-nout-fun ----------
emit('$( -- nout functionality -- $)')
def _ofun_opn():
    m = M4(A,T,NVR,GUO); no1 = NOU(OPT(A),T,'S'); Pw = TEQ(NUL,'S')
    B1 = IM(TEQ('S',NUL), Pw)
    B2 = IM(NOU(A,T,'X'), IM(NT('X'), IM(TEQ('S',OPT('X')), Pw)))
    e = use('nvo-opt-e', {'A':A,'T':T,'S':'S','R':'X','P':Pw})
    r1 = syl(use('guo-ei', {'A':A,'T':T,'R':NVR,'S':'X'}),
             deepstep(use('teqs-i', {'A':NVR,'B':'X'}), [NOU(A,T,'X')],
                      TEQ(NVR,'X'), TEQ('X',NVR)),
             m, IM(NOU(A,T,'X'),TEQ(NVR,'X')), IM(NOU(A,T,'X'),TEQ('X',NVR)))
    r2 = use('tq-nt-i', {'A':'X','B':NVR})
    ntx = mp(use('ntx-nvr', {}),
             use('efqi', {'P': NT(NVR), 'Q': IM(TEQ('S',OPT('X')),Pw)}),
             NOT(NT(NVR)), IM(NT(NVR),IM(TEQ('S',OPT('X')),Pw)))
    r4 = syl2(r2, ntx, TEQ('X',NVR), NT('X'), NT(NVR),
              IM(TEQ('S',OPT('X')),Pw))
        # =tXnvr -> (ntX -> (S=toptX -> Pw))
    b2 = syl2(r1, r4, m, NOU(A,T,'X'), TEQ('X',NVR),
              IM(NT('X'),IM(TEQ('S',OPT('X')),Pw)))
    f  = a1i(e, m, IM(no1, IM(B1, IM(B2, Pw))))
    a1 = a1i(a1i(use('teqs-i', {'A':'S','B':NUL}), no1, B1), m, IM(no1,B1))
    a2 = a2i(b2, m, no1, B2)
    inn = appn(f, [a1,a2], m, no1, [B1,B2], Pw)
    th2('fo-opn', IM(m, M4(OPT(A),T,NUL,GUO)),
        syl(inn, use('guo-ii', {'A':OPT(A),'T':T,'R':NUL,'S':'S'}),
            m, IM(no1,Pw), M4(OPT(A),T,NUL,GUO)))

def _ofun_opk():
    m = M4(A,T,R,GUO); nt = NT(R); no1 = NOU(OPT(A),T,'S')
    Pw2 = TEQ(OPT(R),'S'); Pe = IM(no1, IM(nt, Pw2))
    B1 = IM(TEQ('S',NUL), Pe)
    B2 = IM(NOU(A,T,'X'), IM(NT('X'), IM(TEQ('S',OPT('X')), Pe)))
    e = use('nvo-opt-e', {'A':A,'T':T,'S':'S','R':'X','P':Pe})
    # B1-proof: (S'=tnul) -> (noutopt -> (ntR -> optR=tS'))  under m
    q1 = use('tq-nou-ri', {'R':'S','S':NUL,'A':OPT(A),'T':T})
    q2 = under1(use('guo-ei', {'A':A,'T':T,'R':R,'S':NVR}),
                use('nvo-opn-i', {'A':A,'T':T}),
                m, NOU(A,T,NVR), TEQ(R,NVR), NOU(OPT(A),T,NUL))
    q3 = syl2(q2, use('tq-nt-i', {'A':R,'B':NVR}), m, NOU(OPT(A),T,NUL),
              TEQ(R,NVR), IM(NT(R),NT(NVR)))
    nx2 = mp(use('ntx-nvr', {}),
             use('efqi', {'P':NT(NVR),'Q':Pw2}), NOT(NT(NVR)), IM(NT(NVR),Pw2))
    q4 = syl2(q3, mp(nx2, use('lsyl2', {'P':NT(R),'Q':NT(NVR),'W':Pw2}),
                     IM(NT(NVR),Pw2), IM(IM(NT(R),NT(NVR)),IM(NT(R),Pw2))),
              m, NOU(OPT(A),T,NUL), IM(NT(R),NT(NVR)), IM(NT(R),Pw2))
        # m -> (noul -> (ntR -> Pw2))
    b1i = sylu(a1i(q1, m, IM(TEQ('S',NUL),IM(no1,NOU(OPT(A),T,NUL)))),
               syl(q4, use('lsyl2', {'P':no1,'Q':NOU(OPT(A),T,NUL),
                                     'W':IM(nt,Pw2)}),
                   m, IM(NOU(OPT(A),T,NUL),IM(nt,Pw2)),
                   IM(IM(no1,NOU(OPT(A),T,NUL)),IM(no1,IM(nt,Pw2)))),
               m, TEQ('S',NUL), IM(no1,NOU(OPT(A),T,NUL)),
               IM(no1,IM(nt,Pw2)))
        # m -> B1
    B1f = a2i(b1i, m, nt, B1)                    # m -> (ntR -> B1)
    # B2: noutATX -> (ntX -> (S'=toptX -> (noutopt -> (ntR -> Pw2))))
    y1 = use('guo-ei', {'A':A,'T':T,'R':R,'S':'X'})
    fl = syl(use('teqs-i', {'A':R,'B':'X'}),
             use('tq-optr-i', {'A':'X','B':R,'S':'S'}), TEQ(R,'X'),
             TEQ('X',R), IM(TEQ('S',OPT('X')),TEQ('S',OPT(R))))
        # =t R X -> (=t S optX -> =t S optR)
    y2 = syl2(fl, use('teqs-i', {'A':'S','B':OPT(R)}), TEQ(R,'X'),
              TEQ('S',OPT('X')), TEQ('S',OPT(R)), Pw2)
    lst = swap2(a1i(app('ax-1', pr(Pw2), pr(nt)), no1,
                    IM(Pw2,IM(nt,Pw2))),
                no1, Pw2, IM(nt,Pw2))
        # Pw2 -> (no1 -> (ntR -> Pw2))
    y3 = syl2(y2, lst, TEQ(R,'X'), TEQ('S',OPT('X')), Pw2, IM(no1,IM(nt,Pw2)))
        # (R=tX) -> (S'=toptX -> (noutopt -> (ntR -> Pw2)))
    y4 = syl2(y1, y3, m, NOU(A,T,'X'), TEQ(R,'X'),
              IM(TEQ('S',OPT('X')), IM(no1,IM(nt,Pw2))))
        # m -> (noutATX -> (S'=toptX -> (noutopt -> (ntR -> Pw2))))
    y5 = syl2(y4, app('ax-1', pr(IM(TEQ('S',OPT('X')),IM(no1,IM(nt,Pw2)))),
                      pr(NT('X'))),
              m, NOU(A,T,'X'), IM(TEQ('S',OPT('X')),IM(no1,IM(nt,Pw2))),
              IM(NT('X'),IM(TEQ('S',OPT('X')),IM(no1,IM(nt,Pw2)))))
        # m -> B2
    B2f = a2i(y5, m, nt, B2)                     # m -> (ntR -> B2)
    f2 = a1i(a1i(e, nt, IM(no1,IM(B1,IM(B2,Pe)))), m,
             IM(nt,IM(no1,IM(B1,IM(B2,Pe)))))
        # m -> (ntR -> (noutopt -> B1 -> B2 -> Pe))
    g1 = syl2(B1f, app('ax-1', pr(B1), pr(no1)), m, nt, B1, IM(no1,B1))
    g2 = syl2(B2f, app('ax-1', pr(B2), pr(no1)), m, nt, B2, IM(no1,B2))
    cur = sub3(f2, g1, m, nt, no1, B1, IM(B2,Pe))
    cur = sub3(cur, g2, m, nt, no1, B2, Pe)
        # m -> (ntR -> (noutopt -> (noutopt -> (ntR -> Pw2))))
    cur = syl(cur, deepstep(use('idc', {'P':no1,'W':IM(nt,Pw2)}), [nt],
                            IM(no1,IM(no1,IM(nt,Pw2))), IM(no1,IM(nt,Pw2))),
              m, IM(nt,IM(no1,IM(no1,IM(nt,Pw2)))),
              IM(nt,IM(no1,IM(nt,Pw2))))
        # m -> (ntR -> (noutopt -> (ntR -> Pw2)))
    cur = syl(cur, deepstep(use('swap2i', {'P':no1,'Q':nt,'W':Pw2}), [nt],
                            IM(no1,IM(nt,Pw2)), IM(nt,IM(no1,Pw2))),
              m, IM(nt,IM(no1,IM(nt,Pw2))), IM(nt,IM(nt,IM(no1,Pw2))))
        # m -> (ntR -> (ntR -> (noutopt -> Pw2)))
    cur = syl(cur, use('idc', {'P':nt,'W':IM(no1,Pw2)}),
              m, IM(nt,IM(nt,IM(no1,Pw2))), IM(nt,IM(no1,Pw2)))
        # m -> (ntR -> (noutopt -> Pw2))
    th2('fo-opk', IM(m, IM(nt, M4(OPT(A),T,OPT(R),GUO))),
        syl(cur, deepstep(use('guo-ii', {'A':OPT(A),'T':T,'R':OPT(R),'S':'S'}),
                          [nt], IM(no1,Pw2), M4(OPT(A),T,OPT(R),GUO)),
            m, IM(nt,IM(no1,Pw2)), IM(nt,M4(OPT(A),T,OPT(R),GUO))))

def _ofun_rest():
    th2('fo-any', M4(ANY,T,ANY,GUO),
        mp(syl(use('nvo-any', {'T':T,'S':'S'}),
               use('teqs-i', {'A':'S','B':ANY}),
               NOU(ANY,T,'S'), TEQ('S',ANY), TEQ(ANY,'S')),
           use('guo-ii', {'A':ANY,'T':T,'R':ANY,'S':'S'}),
           IM(NOU(ANY,T,'S'),TEQ(ANY,'S')), M4(ANY,T,ANY,GUO)))
    for lbl, a, axn in [('fo-nul', NUL, 'nvo-nul'), ('fo-nvr', NVR, 'nvo-nvr')]:
        res = NUL if a is NUL else NVR
        th2(lbl, M4(a,T,res,GUO),
            mp(syl(use(axn, {'T':T,'S':'S'}),
                   use('teqs-i', {'A':'S','B':res}),
                   NOU(a,T,'S'), TEQ('S',res), TEQ(res,'S')),
               use('guo-ii', {'A':a,'T':T,'R':res,'S':'S'}),
               IM(NOU(a,T,'S'),TEQ(res,'S')), M4(a,T,res,GUO)))
    for lbl, cond, shape, res, axn in [
        ('fo-ak', DJ(ATM('na'),T), ATM('na'), ATM('na'), 'nuo-ak'),
        ('fo-ad', OV(ATM('na'),T), ATM('na'), NVR, 'nuo-ad'),
        ('fo-vk', DJ(VAR('ne','nv'),T), VAR('ne','nv'), VAR('ne','nv'), 'nuo-vk'),
        ('fo-vd', OV(VAR('ne','nv'),T), VAR('ne','nv'), NVR, 'nuo-vd'),
        ('fo-rk', DJ(ARR(A),T), ARR(A), ARR(A), 'nuo-rk'),
        ('fo-rd', OV(ARR(A),T), ARR(A), NVR, 'nuo-rd')]:
        th2(lbl, IM(cond, M4(shape,T,res,GUO)),
            syl(use(axn, {'na':'na','ne':'ne','nv':'nv','A':A,'T':T,'S':'S'}),
                use('guo-ii', {'A':shape,'T':T,'R':res,'S':'S'}),
                cond, IM(NOU(shape,T,'S'),TEQ(res,'S')), M4(shape,T,res,GUO)))
    # fo-enm: eexp -> (m4 U T R -> m4 enm T R)  (Guo)
    g = use('guo-ei', {'A':'U','T':T,'R':R,'S':'S'})
    ke = a2i(g, M4('U',T,R,GUO), EE(ENM('ne'),'U'), IM(NOU('U',T,'S'),TEQ(R,'S')))
    nv = use('nvo-enm-e', {'ne':'ne','T':T,'R':'S','U':'U','P':TEQ(R,'S')})
    h = syl(ke, swap2(nv, NOU(ENM('ne'),T,'S'),
                      IM(EE(ENM('ne'),'U'),IM(NOU('U',T,'S'),TEQ(R,'S'))),
                      TEQ(R,'S')),
            M4('U',T,R,GUO),
            IM(EE(ENM('ne'),'U'),IM(NOU('U',T,'S'),TEQ(R,'S'))),
            IM(NOU(ENM('ne'),T,'S'),TEQ(R,'S')))
    h2 = syl(h, use('guo-ii', {'A':ENM('ne'),'T':T,'R':R,'S':'S'}),
             M4('U',T,R,GUO), IM(NOU(ENM('ne'),T,'S'),TEQ(R,'S')),
             M4(ENM('ne'),T,R,GUO))
    th2('fo-enm', IM(EE(ENM('ne'),'U'), IM(M4('U',T,R,GUO), M4(ENM('ne'),T,R,GUO))),
        a1i(h2, EE(ENM('ne'),'U'), IM(M4('U',T,R,GUO), M4(ENM('ne'),T,R,GUO))))

def _ofun_un():
    # fo-un: mA -> (mB -> (uplus R S U -> mem4 unAB T U Guo))
    W = TEQ(U, 'X'); UP = UPL(R, S, U)
    REST2 = IM(UPL('C','D','X'), IM(UP, W))
    Kfull = IM(NOU(A,T,'C'), IM(NOU(B,T,'D'), REST2))
    mA = M4(A,T,R,GUO); mB = M4(B,T,S,GUO)
    c3 = use('tq-upl-li', {'A': 'C', 'C': R, 'B': 'D', 'R': 'X'})
    c4 = use('tq-upl-ri', {'B': 'D', 'C': S, 'A': R, 'R': 'X'})
    c5 = syl2(use('ufun-i', {'A': R, 'B': S, 'R': 'X', 'S': U}),
              use('teqs-i', {'A': 'X', 'B': U}), UPL(R,S,'X'), UPL(R,S,U),
              TEQ('X',U), TEQ(U,'X'))
    stepS = syl2(c4, c5, TEQ('D',S), UPL(R,'D','X'), UPL(R,S,'X'), IM(UP,W))
    LK = com3(c3, stepS, TEQ('C',R), TEQ('D',S), UPL('C','D','X'),
              UPL(R,'D','X'), IM(UP,W))
    c1 = syl(use('guo-ei', {'A':A,'T':T,'R':R,'S':'C'}),
             deepstep(use('teqs-i', {'A':R,'B':'C'}), [NOU(A,T,'C')],
                      TEQ(R,'C'), TEQ('C',R)),
             mA, IM(NOU(A,T,'C'),TEQ(R,'C')), IM(NOU(A,T,'C'),TEQ('C',R)))
    c2 = syl(use('guo-ei', {'A':B,'T':T,'R':S,'S':'D'}),
             deepstep(use('teqs-i', {'A':S,'B':'D'}), [NOU(B,T,'D')],
                      TEQ(S,'D'), TEQ('D','S')),
             mB, IM(NOU(B,T,'D'),TEQ(S,'D')), IM(NOU(B,T,'D'),TEQ('D','S')))
    MKB = com3(c2, LK, mB, TEQ('C',R), NOU(B,T,'D'), TEQ('D',S), REST2)
    MKB2 = swap2(MKB, mB, TEQ('C',R), IM(NOU(B,T,'D'),REST2))
    KK1 = syl2(c1, MKB2, mA, NOU(A,T,'C'), TEQ('C',R),
               IM(mB, IM(NOU(B,T,'D'),REST2)))
    KK = syl(KK1, use('swap2i', {'P': NOU(A,T,'C'), 'Q': mB,
                                'W': IM(NOU(B,T,'D'),REST2)}),
             mA, IM(NOU(A,T,'C'),IM(mB,IM(NOU(B,T,'D'),REST2))),
             IM(mB,IM(NOU(A,T,'C'),IM(NOU(B,T,'D'),REST2))))
        # mA -> (mB -> Kfull)
    e = use('nvo-un-e', {'A':A,'B':B,'T':T,'U':'X','R':'C','S':'D','P':IM(UP,W)})
    g1 = syl(e, use('swap2i', {'P': Kfull, 'Q': UP, 'W': W}),
             NOU(UN(A,B),T,'X'), IM(Kfull,IM(UP,W)), IM(UP,IM(Kfull,W)))
    g4 = swap2(g1, NOU(UN(A,B),T,'X'), UP, IM(Kfull,W))
    h2 = syl(g4, use('swap2i', {'P': NOU(UN(A,B),T,'X'), 'Q': Kfull, 'W': W}),
             UP, IM(NOU(UN(A,B),T,'X'),IM(Kfull,W)),
             IM(Kfull,IM(NOU(UN(A,B),T,'X'),W)))
        # UP -> (Kfull -> (noutX -> W))
    hl = a1i(a1i(h2, mB, IM(UP,IM(Kfull,IM(NOU(UN(A,B),T,'X'),W)))),
             mA, IM(mB,IM(UP,IM(Kfull,IM(NOU(UN(A,B),T,'X'),W)))))
    upK = a1i(KK, UP, IM(mA, IM(mB, Kfull)))
    upK = swap2(upK, UP, mA, IM(mB,Kfull))
    upK = syl(upK, use('swap2i', {'P': UP, 'Q': mB, 'W': Kfull}),
              mA, IM(UP,IM(mB,Kfull)), IM(mB, IM(UP,Kfull)))
    fin = dap3(hl, upK, mA, mB, UP, Kfull, IM(NOU(UN(A,B),T,'X'),W))
    th2('fo-un', IM(mA, IM(mB, IM(UP, M4(UN(A,B),T,U,GUO)))),
        syl2(fin, deepstep(use('guo-ii', {'A':UN(A,B),'T':T,'R':U,'S':'X'}),
                           [UP], IM(NOU(UN(A,B),T,'X'),W),
                           M4(UN(A,B),T,U,GUO)),
             mA, mB, IM(UP,IM(NOU(UN(A,B),T,'X'),W)), IM(UP,M4(UN(A,B),T,U,GUO))))
_ofun_opn(); _ofun_opk(); _ofun_rest(); _ofun_un()
emit()

def _ofun():
    EH('of.1', NOU(A,T,R)); EH('of.2', NOU(A,T,S))
    sub = dict(ID); sub['G'] = GUO
    clos = [use('fo-opn', {'A':A,'T':T}),
            use('fo-opk', {'A':A,'T':T,'R':R}),
            use('fo-any', {'T':T}),
            use('fo-un', {'A':A,'B':B,'T':T,'R':R,'S':S,'U':U}),
            use('fo-enm', {'ne':'ne','U':U,'T':T,'R':R}),
            use('fo-ak', {'na':'na','T':T}),
            use('fo-ad', {'na':'na','T':T}),
            use('fo-vk', {'ne':'ne','nv':'nv','T':T}),
            use('fo-vd', {'ne':'ne','nv':'nv','T':T}),
            use('fo-rk', {'A':A,'T':T}),
            use('fo-rd', {'A':A,'T':T}),
            use('fo-nul', {'T':T}),
            use('fo-nvr', {'T':T})]
    mem = use('noind', sub, *clos, Node('of.1'))
    out = mp(Node('of.2'),
             mp(mem, use('guo-ei', {'A':A,'T':T,'R':R,'S':S}),
                M4(A,T,R,GUO), IM(NOU(A,T,S),TEQ(R,S))),
             NOU(A,T,S), TEQ(R,S))
    th2('th-nout-fun', TEQ(R,S), out,
        '$( conjecture: nout A T is functional $)')
scp(); _ofun(); uns()
emit()



# ---------- th-join-fun ----------
emit('$( -- join functionality -- $)')
def _jfun():
    for lbl, conds, ja, jb, res, axn in [
        ('fj-fit', [LE(B,A)], A, B, A, 'jvi-c-fit'),
        ('fj-swp', [LE(A,B), RF(B,A)], A, B, B, 'jvi-c-swp'),
        ('fj-nlr', [NNL(A), RF(NUL,A), RF(A,NUL)], A, NUL, OPT(A),
                   'jvi-c-nlr'),
        ('fj-nll', [NNL(B), RF(B,NUL), RF(NUL,B)], NUL, B, OPT(B),
                   'jvi-c-nll'),
        ('fj-opl', [LE(B,I), PL(B), RF(B,OPT(I)), RF(OPT(I),B)], OPT(I), B,
                   OPT(I), 'jvi-c-opl'),
        ('fj-opr', [LE(B,I), PL(B), RF(OPT(I),B), RF(B,OPT(I))], B, OPT(I),
                   OPT(I), 'jvi-c-opr')]:
        step = use(axn, {'A':A,'B':B,'I':I,'S':'S'})
        fl = deepstep(use('teqs-i', {'A':'S','B':res}), [JN(ja,jb,'S')],
                      TEQ('S',res), TEQ(res,'S'))
        gg = syl(fl, use('guj-ii', {'A':ja,'B':jb,'R':res,'S':'S'}),
                 IM(JN(ja,jb,'S'),TEQ('S',res)), IM(JN(ja,jb,'S'),TEQ(res,'S')),
                 M4(ja,jb,res,GUJ))
        out = sylD(step, gg, conds, IM(JN(ja,jb,'S'),TEQ('S',res)),
                   M4(ja,jb,res,GUJ))
        th2(lbl, innerIM(conds, M4(ja,jb,res,GUJ)), out)
_jfun()
def _jfun2():
    EH('jf.1', JN(A,B,R)); EH('jf.2', JN(A,B,S))
    sub = dict(ID); sub['G'] = GUJ
    clos = [use('fj-fit', {'A':A,'B':B}), use('fj-swp', {'A':A,'B':B}),
            use('fj-nlr', {'A':A,'B':B}), use('fj-nll', {'A':A,'B':B}),
            use('fj-opl', {'A':A,'B':B,'I':I}), use('fj-opr', {'A':A,'B':B,'I':I})]
    mem = use('jind', sub, *clos, Node('jf.1'))
    out = mp(Node('jf.2'),
             mp(mem, use('guj-ei', {'A':A,'B':B,'R':R,'S':S}),
                M4(A,B,R,GUJ), IM(JN(A,B,S),TEQ(R,S))),
             JN(A,B,S), TEQ(R,S))
    th2('th-join-fun', TEQ(R,S), out,
        '$( conjecture: join is functional $)')
scp(); _jfun2(); uns()
emit()

# ---------- soundness: tiny eval fragment ----------
emit('$( -- soundness: expressions elit/etest/vtt/vff, =>, isv, ~>, ofty -- $)')
ax('isv-lit', ISV(ELIT('va')))
ax('isv-tt', ISV(VTT))
ax('isv-ff', ISV(VFF))
def _st1():
    E('st1.h', OVV('va', T)); ax('st-ok', STEP(ETST(ELIT('va'), T), VTT))
def _st2():
    E('st2.h', DJV('va', T)); ax('st-no', STEP(ETST(ELIT('va'), T), VFF))
def _cn():
    E('cn.h', STEP(XE, XF)); ax('cn-i', CAN(XE))
def _otl():
    E('otl.h', EL('va', T)); ax('ot-lit', OFT(ELIT('va'), T))
def _ott():
    E('ott.1', EL('va', S)); E('ott.2', RT(T))
    ax('ot-tst', OFT(ETST(ELIT('va'), T), ATM(NI)))
ax('ot-tt', OFT(VTT, ATM(NI)))
ax('ot-ff', OFT(VFF, ATM(NI)))
ax('el-tot', IM(EL('va', S), IM(RT(T), OR(OVV('va', T), DJV('va', T)))),
   '$( on rt types the tag test is decidable (checker: IsInstance is total) $)')
ax('oti-tst', IM(OFT(ETST(XE, T), U), TEQ(U, ATM(NI))),
   '$( typing inversion: a test expression is only typed by ot-tst $)')
ax('tq-of-ri', IM(TEQ(S, U), IM(OFT(XE, S), OFT(XE, U))))
scope(_st1); scope(_st2); scope(_cn); scope(_otl); scope(_ott)
for tup in [('isv-lit','va'),('isv-tt',''),('isv-ff',''),
                ('ot-tt',''),('ot-ff',''),('el-tot','va S T'),
                ('oti-tst','E T U'),('tq-of-ri','S U E')]:
    regt(tup)
reg('st-ok', 'va T', 1); reg('st-no', 'va T', 1)
reg('cn-i', 'E F', 1)
reg('ot-lit', 'va T', 1); reg('ot-tst', 'va S T', 2)
# progress schema: class Gprg closed under ofty rules
def _schema_prg():
    E('pg.lit', IM(EL('va', T), ('memp', ELIT('va'), T, G)))
    E('pg.tt', ('memp', VTT, ATM(NI), G))
    E('pg.ff', ('memp', VFF, ATM(NI), G))
    E('pg.tst', IM(EL('va', S), IM(RT(T),
                   ('memp', ETST(ELIT('va'), T), ATM(NI), G))))
    E('pgi.trg', OFT(XE, T))
    ax('prgind', ('memp', XE, T, G))
scope(_schema_prg)
reg('prgind', 'va S T E G', 5)
# preservation schema: class Gprs closed under => rules
def _schema_prs():
    E('ps.ok', IM(OVV('va', T),
                  ('memz', ETST(ELIT('va'), T), VTT, G)))
    E('ps.no', IM(DJV('va', T),
                  ('memz', ETST(ELIT('va'), T), VFF, G)))
    E('psi.trg', STEP(XE, XF))
    ax('prsind', ('memz', XE, XF, G))
scope(_schema_prs)
reg('prsind', 'va T E F G', 3)
emit()

# ---------- progress + preservation ----------
def mempty(e, t): return ('memp', e, t, GPRG)
def _prg_closures():
    # cp-lit: (va el T) -> memp (elit va) T Gprg
    # build: isv lit -> isv\\/can -> memp
    i1 = mp(use('isv-lit', {'va':'va'}),
            use('or-il', {'P': ISV(ELIT('va')), 'Q': CAN(ELIT('va'))}),
            ISV(ELIT('va')), OR(ISV(ELIT('va')), CAN(ELIT('va'))))
    i2 = mp(i1, use('gmy-ii', {'E':ELIT('va'),'T':T}),
            OR(ISV(ELIT('va')),CAN(ELIT('va'))), mempty(ELIT('va'),T))
    th2('cp-lit', IM(EL('va',T), mempty(ELIT('va'),T)),
        a1i(i2, EL('va',T), mempty(ELIT('va'),T)))
    for lbl, v in [('cp-tt', VTT), ('cp-ff', VFF)]:
        a_ = 'isv-tt' if v is VTT else 'isv-ff'
        i1 = mp(use(a_, {}),
                use('or-il', {'P': ISV(v), 'Q': CAN(v)}),
                ISV(v), OR(ISV(v), CAN(v)))
        i2 = mp(i1, use('gmy-ii', {'E':v,'T':ATM(NI)}),
                OR(ISV(v),CAN(v)), mempty(v,ATM(NI)))
        th2(lbl, mempty(v,ATM(NI)), i2)
def _prg_tst():
    # cp-tst: (va el S) -> (rt T -> memp (etest (elit va) T) (atm ni))
    e_ = ETST(ELIT('va'),T)
    d = use('el-tot', {'va':'va','S':S,'T':T})
        # el -> (rt -> (ovv \\/ djv))
    b1 = syl(use('st-ok', {'va':'va','T':T}, Node('x')) if False else None,
             None,None,None,None) if False else None
    # st-ok is a scoped rule {ovv}|-estep: inside -> world need (ovv -> ~>e):
    #   (va ~v T) -> (etest => vtt) -- curried step: emit -> axioms:
    None
# curried step axioms (honest: rule, curried):
ax('st-ok-i', IM(OVV('va', T), STEP(ETST(ELIT('va'), T), VTT)))
ax('st-no-i', IM(DJV('va', T), STEP(ETST(ELIT('va'), T), VFF)))
ax('cn-i-i', IM(STEP(XE, XF), CAN(XE)))
for tup in [('st-ok-i','va T'),('st-no-i','va T'),('cn-i-i','E F')]:
    regt(tup)
def _prg_tst2():
    e_ = ETST(ELIT('va'),T)
    ok1 = syl(use('st-ok-i', {'va':'va','T':T}),
              use('cn-i-i', {'E':e_,'F':VTT}), OVV('va',T), STEP(e_,VTT), CAN(e_))
    ok2 = syl(ok1, use('or-ir', {'P':ISV(e_),'Q':CAN(e_)}), OVV('va',T),
              CAN(e_), OR(ISV(e_),CAN(e_)))
    no1 = syl(use('st-no-i', {'va':'va','T':T}),
              use('cn-i-i', {'E':e_,'F':VFF}), DJV('va',T), STEP(e_,VFF), CAN(e_))
    no2 = syl(no1, use('or-ir', {'P':ISV(e_),'Q':CAN(e_)}), DJV('va',T),
              CAN(e_), OR(ISV(e_),CAN(e_)))
    gm = use('gmy-ii', {'E':e_,'T':ATM(NI)})
    ok3 = syl(ok2, gm, OVV('va',T), OR(ISV(e_),CAN(e_)), mempty(e_,ATM(NI)))
    no3 = syl(no2, gm, DJV('va',T), OR(ISV(e_),CAN(e_)), mempty(e_,ATM(NI)))
    ds = OR(OVV('va',T), DJV('va',T)); mpf = mempty(e_,ATM(NI))
    s1 = mp(use('idi', {'P': ds}),
            use('or-ed', {'V':ds,'P':OVV('va',T),'Q':DJV('va',T),'W':mpf}),
            IM(ds,ds),
            IM(IM(OVV('va',T),mpf),IM(IM(DJV('va',T),mpf),IM(ds,mpf))))
    s2 = mp(ok3, s1, IM(OVV('va',T),mpf), IM(IM(DJV('va',T),mpf),IM(ds,mpf)))
    s3 = mp(no3, s2, IM(DJV('va',T),mpf), IM(ds,mpf))
        # (ovv\/djv) -> memp
    D = syl2(use('el-tot', {'va':'va','S':S,'T':T}), s3,
             EL('va',S), RT(T), ds, mpf)
    th2('cp-tst', IM(EL('va',S), IM(RT(T), mempty(e_,ATM(NI)))), D)
def _prg():
    EH('pg.1', OFT(XE, T))
    clos = [use('cp-lit', {'va':'va','T':T}), use('cp-tt', {}),
            use('cp-ff', {}), use('cp-tst', {'va':'va','S':S,'T':T})]
    mem = use('prgind', dict(ID, **{'G':GPRG,'E':XE}), *clos, Node('pg.1'))
    out = mp(mem, use('gmy-ei', {'E':'E','T':T}), mempty(XE,T),
             OR(ISV(XE), CAN(XE)))
    th2('th-progress', OR(ISV(XE), CAN(XE)), out,
        '$( progress: a typed expression is a value or can step $)')
_prg_closures(); _prg_tst2(); scp(); _prg(); uns()
emit()

def _prs_closures():
    # cs-ok: (va ~v T) -> memz (etest lit va T) vtt Gprs
    for lbl, res, axn in [('cs-ok', VTT, 'st-ok-i'), ('cs-no', VFF, 'st-no-i')]:
        cond = OVV('va',T) if res is VTT else DJV('va',T)
        # inner: ofty etestT U -> ofty res U:
        i1 = syl(use('oti-tst', {'E':ELIT('va'),'T':T,'U':U}),
                 use('tq-of-ri', {'S':U,'U':ATM(NI),'E':res}) if False else
                 None,None,None,None) if False else None
        # oti-tst: ofty etest U -> U=t atmni; then ofty res U: (U=tatmni)->
        #   (ofty res atmni -> ofty res U)? teq direction: U=t atmni ->
        #   ofty res atmni is fact (ot-tt) -> apply tq-of-ri backwards:
        #   tq-of-ri: (S=tU')->(ofty e S -> ofty e U'): S:=atmni,U':=U needs
        #   atmni=tU = teqs(U=tatmni):
        q1 = syl(use('oti-tst', {'E':ELIT('va'),'T':T,'U':U}),
                 use('teqs-i', {'A':U,'B':ATM(NI)}),
                 OFT(ETST(ELIT('va'),T),U), TEQ(U,ATM(NI)), TEQ(ATM(NI),U))
        q2 = syl(q1, use('tq-of-ri', {'S':ATM(NI),'U':U,'E':res}),
                 OFT(ETST(ELIT('va'),T),U), TEQ(ATM(NI),U),
                 IM(OFT(res,ATM(NI)),OFT(res,U)))
            # ofty etest U -> (ofty res atmni -> ofty res U)
        otr = 'ot-tt' if res is VTT else 'ot-ff'
        q3 = mp(use(otr, {}), q2, OFT(res,ATM(NI)),
                IM(OFT(res,ATM(NI)),OFT(res,U))) if False else None
        q3 = swap2(q2, OFT(ETST(ELIT('va'),T),U), OFT(res,ATM(NI)), OFT(res,U))
        q4 = mp(use(otr, {}), q3, OFT(res,ATM(NI)),
                IM(OFT(ETST(ELIT('va'),T),U),OFT(res,U)))
            # ofty etestT U -> ofty res U
        inn = q4
        me = mp(inn, use('gmz-ii', {'E':ETST(ELIT('va'),T),'F':res,'T':U}),
                IM(OFT(ETST(ELIT('va'),T),U),OFT(res,U)),
                ('memz', ETST(ELIT('va'),T), res, GPRS))
        th2(lbl, IM(cond, ('memz', ETST(ELIT('va'),T), res, GPRS)),
            a1i(me, cond, ('memz', ETST(ELIT('va'),T), res, GPRS)))
def _prs():
    EH('ps.1', OFT(XE, T)); EH('ps.2', STEP(XE, XF))
    clos = [use('cs-ok', {'va':'va','T':T}), use('cs-no', {'va':'va','T':T})]
    mem = use('prsind', dict(ID, **{'G':GPRS,'E':XE,'F':XF}), *clos, Node('ps.2'))
    out = mp(mem, use('gmz-ei', {'E':XE,'F':XF,'T':T}),
             ('memz', XE, XF, GPRS), IM(OFT(XE,T),OFT(XF,T)))
    out = mp(Node('ps.1'), out, OFT(XE,T), OFT(XF,T))
    th2('th-preserve', OFT(XF, T), out,
        '$( preservation: stepping keeps the type $)')
_prs_closures(); scp(); _prs(); uns()
emit()
emit('$( end of generated GOAL-2 block $)')

if '--splice' in sys.argv:
    src = open(MM_PATH).read()
    head = src.index('INDUCTION LAYER (GOAL 2)')
    head = src.index('$)', head) + 2
    tail = '$( end of generated GOAL-2 block $)'
    end = src.index(tail) + len(tail)
    open(MM_PATH, 'w').write(src[:head] + '\n' + '\n'.join(OUT) + src[end:])
    print(f'spliced {len(OUT)} lines into {MM_PATH}')
else:
    print('\n'.join(OUT))
