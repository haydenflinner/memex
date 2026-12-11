$( kakeya.mm -- a finite-field fragment for Dvir's Kakeya argument.
   ===========================================================================
   Dvir's one-page proof (2008): a Kakeya set K in F_q^n (a line in every
   direction) has |K| >= binom(q+n-1,n) >= q^n/n!.  The argument needs
   polynomials over F_q: the vanishing lemma (a polynomial of per-variable
   degree < q that vanishes on all of F_q^n is the zero polynomial), the
   homogeneous-part trick (leading form vanishes on the nonzero directions),
   and a dimension count over monomials.

   Honest boundary of this fragment: it carries the FIELD layer the
   algebraic steps stand on -- equality, the ring and inverse axioms, and
   proved derived laws (right congruence, cancellation, 0*x = 0, -(-x) = x,
   -0 = 0).  Polynomials need a naturals sort for degree and induction over
   it; the fragment has none, so the polynomial signature and the three
   paper lemmas are stated as trusted axioms at the end -- the review
   surface for what remains unmechanized.
   ===========================================================================
$)

$c fq wff ( ) 0 1 + . - iv = /= $.

$v x y z u v w $.
xf $f fq x $. yf $f fq y $. zf $f fq z $.
uf $f fq u $. vf $f fq v $. wf $f fq w $.

$( -----------------------------------------------------------------------
   Syntax: field elements and equality.
   -----------------------------------------------------------------------
$)
f0   $a fq 0 $.
f1   $a fq 1 $.
fadd $a fq ( x + y ) $.
fmul $a fq ( x . y ) $.
fneg $a fq ( - x ) $.
fiv  $a fq ( iv x ) $.

$( equality: an equivalence plus congruence for every operator. $)
eqi $a wff ( x = x ) $.
${
  eqs.h $e wff ( x = y ) $.
  eqs   $a wff ( y = x ) $.
$}
${
  eqt.1 $e wff ( x = y ) $.
  eqt.2 $e wff ( y = z ) $.
  eqt   $a wff ( x = z ) $.
$}
${
  cadd.h $e wff ( x = y ) $.
  cadd  $a wff ( ( x + z ) = ( y + z ) ) $.
$}
${
  cmul.h $e wff ( x = y ) $.
  cmul  $a wff ( ( x . z ) = ( y . z ) ) $.
$}
${
  cneg.h $e wff ( x = y ) $.
  cneg  $a wff ( ( - x ) = ( - y ) ) $.
$}
${
  cneq.h1 $e wff ( x = y ) $.
  cneq.h2 $e wff ( x /= z ) $.
  cneq    $a wff ( y /= z ) $.
$}

$( -----------------------------------------------------------------------
   Field axioms.  One axiom per field law; `iv` is multiplicative inverse,
   guarded by /= 0 the way the paper quantifies over nonzero elements.
   -----------------------------------------------------------------------
$)
addc $a wff ( ( x + y ) = ( y + x ) ) $.
adda $a wff ( ( ( x + y ) + z ) = ( x + ( y + z ) ) ) $.
add0 $a wff ( ( x + 0 ) = x ) $.
addi $a wff ( ( x + ( - x ) ) = 0 ) $.
mulc $a wff ( ( x . y ) = ( y . x ) ) $.
mula $a wff ( ( ( x . y ) . z ) = ( x . ( y . z ) ) ) $.
mul1 $a wff ( ( x . 1 ) = x ) $.
${
  muli.h $e wff ( x /= 0 ) $.
  muli   $a wff ( ( x . ( iv x ) ) = 1 ) $.
$}
dist $a wff ( ( x . ( y + z ) ) = ( ( x . y ) + ( x . z ) ) ) $.
n01  $a wff ( 0 /= 1 ) $.

$( -----------------------------------------------------------------------
   Derived field laws -- the identities the polynomial argument rewrites
   with.  All proved from the axioms above.
   -----------------------------------------------------------------------
$)

$( left zero for +: (0 + x) = x, by commutativity + right identity. $)
t-add0l $p wff ( ( 0 + x ) = x ) $=
  f0 xf fadd xf f0 fadd xf f0 xf addc xf add0 eqt $.

$( left unit for .: (1 . x) = x. $)
t-mul1l $p wff ( ( 1 . x ) = x ) $=
  f1 xf fmul xf f1 fmul xf f1 xf mulc xf mul1 eqt $.

$( right congruence for +: from x = y infer (z + x) = (z + y). $)
${
  t-cadd-r.h $e wff ( x = y ) $.
  t-cadd-r $p wff ( ( z + x ) = ( z + y ) ) $=
    zf xf fadd yf zf fadd zf yf fadd
    zf xf fadd xf zf fadd yf zf fadd
    zf xf addc
    xf yf zf t-cadd-r.h cadd
    eqt
    yf zf addc
    eqt $.
$}

$( right congruence for .: from x = y infer (z . x) = (z . y). $)
${
  t-cmul-r.h $e wff ( x = y ) $.
  t-cmul-r $p wff ( ( z . x ) = ( z . y ) ) $=
    zf xf fmul yf zf fmul zf yf fmul
    zf xf fmul xf zf fmul yf zf fmul
    zf xf mulc
    xf yf zf t-cmul-r.h cmul
    eqt
    yf zf mulc
    eqt $.
$}

$( additive cancellation: from (x + z) = (y + z) infer x = y.
   Path: add -z to both sides, collapse each side by assoc + inverse.
   Chain: x = ((x+z)+-z) = ((y+z)+-z) = y. $)
${
  t-canc.h $e wff ( ( x + z ) = ( y + z ) ) $.
  t-canc $p wff ( x = y ) $=
    xf yf zf fadd zf fneg fadd yf
    xf xf zf fadd zf fneg fadd yf zf fadd zf fneg fadd
    xf zf fadd zf fneg fadd xf
    xf zf fadd zf fneg fadd xf zf zf fneg fadd fadd xf
    xf zf zf fneg adda
    xf zf zf fneg fadd fadd xf f0 fadd xf
    zf zf fneg fadd f0 xf zf addi t-cadd-r
    xf add0
    eqt
    eqt
    eqs
    xf zf fadd yf zf fadd zf fneg t-canc.h cadd
    eqt
    yf zf fadd zf fneg fadd yf zf zf fneg fadd fadd yf
    yf zf zf fneg adda
    yf zf zf fneg fadd fadd yf f0 fadd yf
    zf zf fneg fadd f0 yf zf addi t-cadd-r
    yf add0
    eqt
    eqt
    eqt $.
$}

$( annihilator: x . 0 = 0.
   Path: (x.0 + x.0) = x.(0+0) = x.0 = (0 + x.0), so t-canc with
   z := x.0 gives x.0 = 0. $)
t-mul0 $p wff ( ( x . 0 ) = 0 ) $=
  xf f0 fmul f0 xf f0 fmul
  $( canc hyp: (x.0 + x.0) = (0 + x.0), via trans through x.0 $)
  xf f0 fmul xf f0 fmul fadd xf f0 fmul f0 xf f0 fmul fadd
  $( ph1: (x.0 + x.0) = x.0 -- eqs of dist composed with (x.(0+0))=(x.0) $)
  xf f0 fmul xf f0 fmul fadd xf f0 f0 fadd fmul xf f0 fmul
  xf f0 f0 fadd fmul xf f0 fmul xf f0 fmul fadd
  xf f0 f0 dist
  eqs
  f0 f0 fadd f0 xf f0 add0 t-cmul-r
  eqt
  $( ph2: x.0 = (0 + x.0) -- eqs of t-add0l $)
  f0 xf f0 fmul fadd xf f0 fmul
  xf f0 fmul t-add0l
  eqs
  eqt
  t-canc $.

$( negation of zero: -0 = 0.  (-0) = (0 + -0) by left id, = 0 by inv. $)
t-neg0 $p wff ( ( - 0 ) = 0 ) $=
  f0 fneg f0 f0 fneg fadd f0
  f0 f0 fneg fadd f0 fneg
  f0 fneg t-add0l
  eqs
  f0 addi
  eqt $.

$( double negation: -(-x) = x.  (--x + -x) = 0 = (x + -x) by
   commutativity of the inverse sum; cancel with z := -x. $)
t-negneg $p wff ( ( - ( - x ) ) = x ) $=
  xf fneg fneg xf xf fneg
  xf fneg fneg xf fneg fadd f0 xf xf fneg fadd
  xf fneg fneg xf fneg fadd xf fneg xf fneg fneg fadd f0
  xf fneg fneg xf fneg addc
  xf fneg addi
  eqt
  xf xf fneg fadd f0 xf addi eqs
  eqt
  t-canc $.

$( -----------------------------------------------------------------------
   The nat sort: the first piece of the degree/induction layer the
   trusted surface below says it waits for.  `ze` is zero, `sc` the
   successor, `nadd` addition; `=n` is nat equality, kept apart from
   field equality so the sorts never mix silently.  `nadd` recurses on
   its LEFT operand -- the two recursion equations are definitional
   axioms, the same standing as the field axioms.
   -----------------------------------------------------------------------
$)

$c nat ze sc nadd =n nle memn cls -> $.
$v m n k G $.
mf $f nat m $. nf $f nat n $. kf $f nat k $. Gf $f cls G $.

$( constructors: zero and successor. $)
nze $a nat ze $.
nsc $a nat ( sc n ) $.

$( nat equality: an equivalence plus successor congruence. $)
neqi $a wff ( n =n n ) $.
${
  neqs.h $e wff ( m =n n ) $.
  neqs $a wff ( n =n m ) $.
$}
${
  neqt.1 $e wff ( m =n n ) $.
  neqt.2 $e wff ( n =n k ) $.
  neqt  $a wff ( m =n k ) $.
$}
${
  cnsc.h $e wff ( m =n n ) $.
  cnsc $a wff ( ( sc m ) =n ( sc n ) ) $.
$}
${
  cnadd.h1 $e wff ( m =n n ) $.
  cnadd $a wff ( ( m nadd k ) =n ( n nadd k ) ) $.
$}
${
  cnadr.h1 $e wff ( m =n n ) $.
  cnadr $a wff ( ( k nadd m ) =n ( k nadd n ) ) $.
$}

$( addition on nats: recursion on the left operand. $)
naddz $a wff ( ( ze nadd n ) =n n ) $.
nadds $a wff ( ( ( sc m ) nadd n ) =n ( sc ( m nadd n ) ) ) $.

$( -----------------------------------------------------------------------
   A minimal classical fragment ( -> + mp, K, S ) over nat wffs, with
   wff constructors so compound wffs can substitute into the schemas.
   Ported from mucore.mm's logic layer; the parens-infix notation is
   kakeya's own, the proof scripts are the same derivations.
   -----------------------------------------------------------------------
$)
$v P Q W $.
wP $f wff P $. wQ $f wff Q $. wW $f wff W $.

$( wff constructors: implication, nat equality, class membership. $)
wim   $a wff ( P -> Q ) $.
weqn  $a wff ( m =n n ) $.
wmemn $a wff ( memn n G ) $.

$( the Hilbert base: K, S, modus ponens. $)
ax-1 $a wff ( P -> ( Q -> P ) ) $.
ax-2 $a wff ( ( P -> ( Q -> W ) ) -> ( ( P -> Q ) -> ( P -> W ) ) ) $.
${
  mp.p $e wff P $.
  mp.maj $e wff ( P -> Q ) $.
ax-mp $a wff Q $.
$}

$( identity and syllogism, transcribed from mucore.mm. $)
idi $p wff ( P -> P ) $=
  wP wP wP wim wim wP wP wim wP wP ax-1 wP wP wP wim wP wim wim wP wP wP wim wim wP wP wim wim wP wP wP wim ax-1 wP wP wP wim wP ax-2 ax-mp ax-mp $.
${
  syl.1 $e wff ( P -> Q ) $.
  syl.2 $e wff ( Q -> W ) $.
syl $p wff ( P -> W ) $=
  wP wQ wim wP wW wim syl.1 wP wQ wW wim wim wP wQ wim wP wW wim wim wQ wW wim wP wQ wW wim wim syl.2 wQ wW wim wP ax-1 ax-mp wP wQ wW ax-2 ax-mp ax-mp $.
$}

$( the nadd constructor: substitution into nat positions builds terms
   through it. $)
nnadd $a nat ( m nadd n ) $.

$( nat equality in implication form, for object-level chains.  Same
   content as the inference forms above; the audit surface is the pair. $)
cnsi $a wff ( ( m =n n ) -> ( ( sc m ) =n ( sc n ) ) ) $.
ntri $a wff ( ( m =n n ) -> ( ( n =n k ) -> ( m =n k ) ) ) $.
nsymi $a wff ( ( m =n n ) -> ( n =n m ) ) $.
cnaddl $a wff ( ( m =n n ) -> ( ( m nadd k ) =n ( n nadd k ) ) ) $.
cnaddr $a wff ( ( m =n n ) -> ( ( k nadd m ) =n ( k nadd n ) ) ) $.

$( nat ordering as a primitive predicate.  No totality axiom: the degree
   path is all bounds, and bounds are conditional -- transitivity,
   monotonicity and inversion are what the vanishing lemma's induction
   consumes.  ze-inversion is positive (equality, not negation), which
   keeps the fragment free of a negation layer. $)
wnle $a wff ( nle m n ) $.
nleze $a wff ( nle ze n ) $.
nlesc $a wff ( ( nle m n ) -> ( nle ( sc m ) ( sc n ) ) ) $.
nlesci $a wff ( ( nle ( sc m ) ( sc n ) ) -> ( nle m n ) ) $.
nlezei $a wff ( ( nle n ze ) -> ( n =n ze ) ) $.
nletr $a wff ( ( nle m n ) -> ( ( nle n k ) -> ( nle m k ) ) ) $.
nleas $a wff ( ( nle m n ) -> ( ( nle n m ) -> ( m =n n ) ) ) $.

$( -----------------------------------------------------------------------
   Class induction over nats: `memn` membership, the schema `nind`, and
   the first class constant -- cRi, the class of nats that absorb ze on
   the right.  Pattern ported from mucore.mm's mem3/findi layer: the
   intro/elim pair is the class's semantics and is trusted audit surface;
   the schema says any class closed under ze/sc contains every nat.
   -----------------------------------------------------------------------
$)
$c cRi cRs cComm cAssoc cRefl cPR $.
ccRi $a cls cRi $.
cri-ii $a wff ( ( ( n nadd ze ) =n n ) -> ( memn n cRi ) ) $.
cri-ei $a wff ( ( memn n cRi ) -> ( ( n nadd ze ) =n n ) ) $.

$( cRs: the right-successor class -- m absorbs a successor on the right
   of nadd.  n stays free in the pair, the same way mucore's mem3
   classes carry extra arguments. $)
ccRs $a cls cRs $.
crs-ii $a wff ( ( ( m nadd ( sc n ) ) =n ( sc ( m nadd n ) ) ) -> ( memn m cRs ) ) $.
crs-ei $a wff ( ( memn m cRs ) -> ( ( m nadd ( sc n ) ) =n ( sc ( m nadd n ) ) ) ) $.

$( cComm: the commutativity class. $)
ccComm $a cls cComm $.
ccomm-ii $a wff ( ( ( m nadd n ) =n ( n nadd m ) ) -> ( memn m cComm ) ) $.
ccomm-ei $a wff ( ( memn m cComm ) -> ( ( m nadd n ) =n ( n nadd m ) ) ) $.

$( cAssoc: the associativity class.  n and k stay free in the pair. $)
ccAssoc $a cls cAssoc $.
cassoc-ii $a wff ( ( ( ( m nadd n ) nadd k ) =n ( m nadd ( n nadd k ) ) ) -> ( memn m cAssoc ) ) $.
cassoc-ei $a wff ( ( memn m cAssoc ) -> ( ( ( m nadd n ) nadd k ) =n ( m nadd ( n nadd k ) ) ) ) $.

$( cRefl: the reflexivity class -- the smallest possible induction, and
   the end-to-end validation of the nle layer. $)
ccRefl $a cls cRefl $.
crefl-ii $a wff ( ( nle n n ) -> ( memn n cRefl ) ) $.
crefl-ei $a wff ( ( memn n cRefl ) -> ( nle n n ) ) $.

${
  nind.z $e wff ( memn ze G ) $.
  nind.s $e wff ( ( memn m G ) -> ( memn ( sc m ) G ) ) $.
nind $a wff ( memn n G ) $.
$}

$( the capstone of the nat layer: right identity of nadd, by induction.
   z: ( ze nadd ze ) =n ze is naddz itself.  s: from ( m nadd ze ) =n m,
   congruence gives ( sc ( m nadd ze ) ) =n ( sc m ), and nadds rewrites
   the left side to ( ( sc m ) nadd ze ).  nind over cRi, then cri-ei.
   Proof generated by the frame-discipline emitter (see devlog). $)
t-naddze $p wff ( ( n nadd ze ) =n n ) $=
  nf ccRi wmemn nf nze nnadd nf weqn mf nf ccRi nze nze nnadd nze weqn nze ccRi wmemn nze naddz nze cri-ii ax-mp mf ccRi wmemn mf nsc nze nnadd mf nsc weqn mf nsc ccRi wmemn mf ccRi wmemn mf nze nnadd nsc mf nsc weqn mf nsc nze nnadd mf nsc weqn mf ccRi wmemn mf nze nnadd mf weqn mf nze nnadd nsc mf nsc weqn mf cri-ei mf nze nnadd mf cnsi syl mf nsc nze nnadd mf nze nnadd nsc weqn mf nze nnadd nsc mf nsc weqn mf nsc nze nnadd mf nsc weqn wim mf nze nadds mf nsc nze nnadd mf nze nnadd nsc mf nsc ntri ax-mp syl mf nsc cri-ii syl nind nf cri-ei ax-mp $.

$( right-successor distribution: a successor on the right of nadd pops
   out under sc.  Induction on the left operand, the second dogfood of
   the machinery -- the chains run through congruence, symmetry, and a
   Hilbert-style absorption of unconditional facts into the conditional
   chain.  Proof generated by kgen.py (`python3 kgen.py naddsr`). $)
t-naddsr $p wff ( ( m nadd ( sc n ) ) =n ( sc ( m nadd n ) ) ) $=
  mf ccRs wmemn mf nf nsc nnadd mf nf nnadd nsc weqn mf mf ccRs nze nf nsc nnadd nze nf nnadd nsc weqn nze ccRs wmemn nf nsc nze nf nnadd nsc weqn nze nf nsc nnadd nze nf nnadd nsc weqn nze nf nnadd nsc nf nsc weqn nf nsc nze nf nnadd nsc weqn nze nf nnadd nf weqn nze nf nnadd nsc nf nsc weqn nf naddz nze nf nnadd nf cnsi ax-mp nze nf nnadd nsc nf nsc nsymi ax-mp nze nf nsc nnadd nf nsc weqn nf nsc nze nf nnadd nsc weqn nze nf nsc nnadd nze nf nnadd nsc weqn wim nf nsc naddz nze nf nsc nnadd nf nsc nze nf nnadd nsc ntri ax-mp ax-mp nze nf crs-ii ax-mp mf ccRs wmemn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn mf nsc ccRs wmemn mf ccRs wmemn mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn mf ccRs wmemn mf nf nsc nnadd nsc mf nf nnadd nsc nsc weqn mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf ccRs wmemn mf nf nsc nnadd mf nf nnadd nsc weqn mf nf nsc nnadd nsc mf nf nnadd nsc nsc weqn mf nf crs-ei mf nf nsc nnadd mf nf nnadd nsc cnsi syl mf nsc nf nsc nnadd mf nf nsc nnadd nsc weqn mf nf nsc nnadd nsc mf nf nnadd nsc nsc weqn mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn wim mf nf nsc nadds mf nsc nf nsc nnadd mf nf nsc nnadd nsc mf nf nnadd nsc nsc ntri ax-mp syl mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn wim mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn wim mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn wim mf nsc nf nnadd nsc mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn mf nsc nf nnadd mf nf nnadd nsc weqn mf nsc nf nnadd nsc mf nf nnadd nsc nsc weqn mf nf nadds mf nsc nf nnadd mf nf nnadd nsc cnsi ax-mp mf nsc nf nnadd nsc mf nf nnadd nsc nsc nsymi ax-mp mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn ax-1 ax-mp mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn wim wim mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn wim mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn wim wim mf nsc nf nsc nnadd mf nf nnadd nsc nsc mf nsc nf nnadd nsc ntri mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn ax-2 ax-mp ax-mp syl mf nsc nf crs-ii syl nind mf nf crs-ei ax-mp $.

$( commutativity of nadd.  The classic hard induction: z uses both zero
   laws, s chains the successor through the induction hypothesis with
   t-naddsr absorbing the right side -- which is why the successor
   distribution lemma had to come first.  Proof generated by kgen.py
   (`python3 kgen.py naddcomm`). $)
t-naddcomm $p wff ( ( m nadd n ) =n ( n nadd m ) ) $=
  mf ccComm wmemn mf nf nnadd nf mf nnadd weqn mf mf ccComm nze nf nnadd nf nze nnadd weqn nze ccComm wmemn nf nf nze nnadd weqn nze nf nnadd nf nze nnadd weqn nf nze nnadd nf weqn nf nf nze nnadd weqn nf t-naddze nf nze nnadd nf nsymi ax-mp nze nf nnadd nf weqn nf nf nze nnadd weqn nze nf nnadd nf nze nnadd weqn wim nf naddz nze nf nnadd nf nf nze nnadd ntri ax-mp ax-mp nze nf ccomm-ii ax-mp mf ccComm wmemn mf nsc nf nnadd nf mf nsc nnadd weqn mf nsc ccComm wmemn mf ccComm wmemn mf nsc nf nnadd nf mf nnadd nsc weqn mf nsc nf nnadd nf mf nsc nnadd weqn mf ccComm wmemn mf nf nnadd nsc nf mf nnadd nsc weqn mf nsc nf nnadd nf mf nnadd nsc weqn mf ccComm wmemn mf nf nnadd nf mf nnadd weqn mf nf nnadd nsc nf mf nnadd nsc weqn mf nf ccomm-ei mf nf nnadd nf mf nnadd cnsi syl mf nsc nf nnadd mf nf nnadd nsc weqn mf nf nnadd nsc nf mf nnadd nsc weqn mf nsc nf nnadd nf mf nnadd nsc weqn wim mf nf nadds mf nsc nf nnadd mf nf nnadd nsc nf mf nnadd nsc ntri ax-mp syl mf nsc nf nnadd nf mf nnadd nsc weqn nf mf nnadd nsc nf mf nsc nnadd weqn wim mf nsc nf nnadd nf mf nnadd nsc weqn mf nsc nf nnadd nf mf nsc nnadd weqn wim nf mf nnadd nsc nf mf nsc nnadd weqn mf nsc nf nnadd nf mf nnadd nsc weqn nf mf nnadd nsc nf mf nsc nnadd weqn wim nf mf nsc nnadd nf mf nnadd nsc weqn nf mf nnadd nsc nf mf nsc nnadd weqn nf mf t-naddsr nf mf nsc nnadd nf mf nnadd nsc nsymi ax-mp nf mf nnadd nsc nf mf nsc nnadd weqn mf nsc nf nnadd nf mf nnadd nsc weqn ax-1 ax-mp mf nsc nf nnadd nf mf nnadd nsc weqn nf mf nnadd nsc nf mf nsc nnadd weqn mf nsc nf nnadd nf mf nsc nnadd weqn wim wim mf nsc nf nnadd nf mf nnadd nsc weqn nf mf nnadd nsc nf mf nsc nnadd weqn wim mf nsc nf nnadd nf mf nnadd nsc weqn mf nsc nf nnadd nf mf nsc nnadd weqn wim wim mf nsc nf nnadd nf mf nnadd nsc nf mf nsc nnadd ntri mf nsc nf nnadd nf mf nnadd nsc weqn nf mf nnadd nsc nf mf nsc nnadd weqn mf nsc nf nnadd nf mf nsc nnadd weqn ax-2 ax-mp ax-mp syl mf nsc nf ccomm-ii syl nind mf nf ccomm-ei ax-mp $.

$( associativity of nadd.  Same chain skeleton as commutativity, one
   more transitivity link: the left side rewrites twice (congruence of
   nadd, then nadds) before the induction hypothesis applies.  Proof
   generated by kgen.py (`python3 kgen.py naddassoc`). $)
t-naddassoc $p wff ( ( ( m nadd n ) nadd k ) =n ( m nadd ( n nadd k ) ) ) $=
  mf ccAssoc wmemn mf nf nnadd kf nnadd mf nf kf nnadd nnadd weqn mf mf ccAssoc nze nf nnadd kf nnadd nze nf kf nnadd nnadd weqn nze ccAssoc wmemn nf kf nnadd nze nf kf nnadd nnadd weqn nze nf nnadd kf nnadd nze nf kf nnadd nnadd weqn nze nf kf nnadd nnadd nf kf nnadd weqn nf kf nnadd nze nf kf nnadd nnadd weqn nf kf nnadd naddz nze nf kf nnadd nnadd nf kf nnadd nsymi ax-mp nze nf nnadd kf nnadd nf kf nnadd weqn nf kf nnadd nze nf kf nnadd nnadd weqn nze nf nnadd kf nnadd nze nf kf nnadd nnadd weqn wim nze nf nnadd nf weqn nze nf nnadd kf nnadd nf kf nnadd weqn nf naddz nze nf nnadd nf kf cnaddl ax-mp nze nf nnadd kf nnadd nf kf nnadd nze nf kf nnadd nnadd ntri ax-mp ax-mp nze nf kf cassoc-ii ax-mp mf ccAssoc wmemn mf nsc nf nnadd kf nnadd mf nsc nf kf nnadd nnadd weqn mf nsc ccAssoc wmemn mf ccAssoc wmemn mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn mf nsc nf nnadd kf nnadd mf nsc nf kf nnadd nnadd weqn mf ccAssoc wmemn mf nf nnadd kf nnadd nsc mf nf kf nnadd nnadd nsc weqn mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn mf ccAssoc wmemn mf nf nnadd kf nnadd mf nf kf nnadd nnadd weqn mf nf nnadd kf nnadd nsc mf nf kf nnadd nnadd nsc weqn mf nf kf cassoc-ei mf nf nnadd kf nnadd mf nf kf nnadd nnadd cnsi syl mf nsc nf nnadd kf nnadd mf nf nnadd kf nnadd nsc weqn mf nf nnadd kf nnadd nsc mf nf kf nnadd nnadd nsc weqn mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn wim mf nf nnadd nsc kf nnadd mf nf nnadd kf nnadd nsc weqn mf nsc nf nnadd kf nnadd mf nf nnadd kf nnadd nsc weqn mf nf nnadd kf nadds mf nsc nf nnadd kf nnadd mf nf nnadd nsc kf nnadd weqn mf nf nnadd nsc kf nnadd mf nf nnadd kf nnadd nsc weqn mf nsc nf nnadd kf nnadd mf nf nnadd kf nnadd nsc weqn wim mf nsc nf nnadd mf nf nnadd nsc weqn mf nsc nf nnadd kf nnadd mf nf nnadd nsc kf nnadd weqn mf nf nadds mf nsc nf nnadd mf nf nnadd nsc kf cnaddl ax-mp mf nsc nf nnadd kf nnadd mf nf nnadd nsc kf nnadd mf nf nnadd kf nnadd nsc ntri ax-mp ax-mp mf nsc nf nnadd kf nnadd mf nf nnadd kf nnadd nsc mf nf kf nnadd nnadd nsc ntri ax-mp syl mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn mf nf kf nnadd nnadd nsc mf nsc nf kf nnadd nnadd weqn wim mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn mf nsc nf nnadd kf nnadd mf nsc nf kf nnadd nnadd weqn wim mf nf kf nnadd nnadd nsc mf nsc nf kf nnadd nnadd weqn mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn mf nf kf nnadd nnadd nsc mf nsc nf kf nnadd nnadd weqn wim mf nsc nf kf nnadd nnadd mf nf kf nnadd nnadd nsc weqn mf nf kf nnadd nnadd nsc mf nsc nf kf nnadd nnadd weqn mf nf kf nnadd nadds mf nsc nf kf nnadd nnadd mf nf kf nnadd nnadd nsc nsymi ax-mp mf nf kf nnadd nnadd nsc mf nsc nf kf nnadd nnadd weqn mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn ax-1 ax-mp mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn mf nf kf nnadd nnadd nsc mf nsc nf kf nnadd nnadd weqn mf nsc nf nnadd kf nnadd mf nsc nf kf nnadd nnadd weqn wim wim mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn mf nf kf nnadd nnadd nsc mf nsc nf kf nnadd nnadd weqn wim mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn mf nsc nf nnadd kf nnadd mf nsc nf kf nnadd nnadd weqn wim wim mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc mf nsc nf kf nnadd nnadd ntri mf nsc nf nnadd kf nnadd mf nf kf nnadd nnadd nsc weqn mf nf kf nnadd nnadd nsc mf nsc nf kf nnadd nnadd weqn mf nsc nf nnadd kf nnadd mf nsc nf kf nnadd nnadd weqn ax-2 ax-mp ax-mp syl mf nsc nf kf cassoc-ii syl nind mf nf kf cassoc-ei ax-mp $.

$( reflexivity of nle -- the trivial induction, and the end-to-end
   validation of the ordering layer: z is nleze itself, s is one
   monotonicity step.  Proof generated by kgen.py (`python3 kgen.py
   nlerefl`). $)
t-nlerefl $p wff ( nle n n ) $=
  nf ccRefl wmemn nf nf wnle mf nf ccRefl nze nze wnle nze ccRefl wmemn nze nleze nze crefl-ii ax-mp mf ccRefl wmemn mf nsc mf nsc wnle mf nsc ccRefl wmemn mf ccRefl wmemn mf mf wnle mf nsc mf nsc wnle mf crefl-ei mf mf nlesc syl mf nsc crefl-ii syl nind nf crefl-ei ax-mp $.



$( -----------------------------------------------------------------------


   Trusted surface: the polynomial layer the paper needs and this
   fragment cannot yet state internally.

   What is missing and why: degree is a natural number, "per-variable
   degree < q" quantifies over n exponent vectors, and the vanishing
   lemma is proved by induction on the number of variables -- all of
   which need a nat sort with its own induction schema (the mucore
   `findi`-style layer, but over N).  Adding one is the next extension.

   Until then the three paper lemmas are declared here as axioms over an
   opaque polynomial signature: `pl` (polynomials in n variables),
   `pev` (evaluation at a field point -- the point is the fragment's
   single fq, so this models the UNIVARIATE restriction only; n-variable
   evaluation needs a tuple sort), `deg` (total degree,
   now a genuine nat since the nat sort landed) and `qn` (the field
   cardinality as a nat constant), and `p0` (the zero polynomial), `padd`/`psmul`/
   `phom` (top homogeneous part).  The axioms say exactly what the paper
   uses; a reviewer checks them against Dvir's three lines, and the
   nat-sort extension is what would turn them into theorems.
   -----------------------------------------------------------------------
$)

$c pl p0 padd pmul pev phom deg qn vanishes =p px pconst pneg pquot el idx pprod $.
$v p q r a b t $.
pf $f pl p $. qf $f pl q $. rf $f pl r $.
af $f fq a $. bf $f fq b $. tf $f fq t $.

fp0    $a pl p0 $.
fpadd  $a pl ( padd p q ) $.
fpmul  $a pl ( pmul p q ) $.
fpx    $a pl px $.            $( the monomial x $)
fpconst $a pl ( pconst a ) $.  $( scalar embedding: constant polynomials $)
fpneg  $a pl ( pneg p ) $.
fpquot $a pl ( pquot p a ) $.  $( quotient by (x - a), constructive division $)
fpev   $a fq ( pev p a ) $.
fphom  $a pl ( phom p ) $.
fvan   $a wff ( vanishes p ) $.   $( p vanishes at every field element $)
pdeg   $a nat ( deg p ) $.      $( total degree, now a genuine nat $)
nqn    $a nat qn $.             $( the field cardinality, as a nat constant $)

$( evaluation respects the algebra the fragment proves. $)
${
  pevc.h $e wff ( a = b ) $.
  pevc    $a wff ( ( pev p a ) = ( pev p b ) ) $.
$}
eval-add $a wff ( ( pev ( padd p q ) a ) = ( ( pev p a ) + ( pev q a ) ) ) $.
eval-mul $a wff ( ( pev ( pmul p q ) a ) = ( ( pev p a ) . ( pev q a ) ) ) $.

$( -----------------------------------------------------------------------
   the polynomial algebra layer: equality, the additive group, and
   constructive division.  =p is FORMAL polynomial equality -- not
   evaluational.  Over a finite field the two differ exactly by the
   vanishing lemma's content (x^q - x vanishes everywhere and is not
   zero), so =p must be primitive: the equivalence + congruence surface
   below is the standard substitution-of-equals auditor reading.
   -----------------------------------------------------------------------
$)
peqi  $a wff ( p =p p ) $.
${
  ptrt.1 $e wff ( p =p q ) $.
  ptrt.2 $e wff ( q =p r ) $.
  ptrt $a wff ( p =p r ) $.
$}
${
  psym.h $e wff ( p =p q ) $.
  psym $a wff ( q =p p ) $.
$}
${
  cpaddl.h $e wff ( p =p q ) $.
  cpaddl $a wff ( ( padd p r ) =p ( padd q r ) ) $.
$}
${
  cpaddr.h $e wff ( p =p q ) $.
  cpaddr $a wff ( ( padd r p ) =p ( padd r q ) ) $.
$}
${
  cpmull.h $e wff ( p =p q ) $.
  cpmull $a wff ( ( pmul p r ) =p ( pmul q r ) ) $.
$}
${
  cpmulr.h $e wff ( p =p q ) $.
  cpmulr $a wff ( ( pmul r p ) =p ( pmul r q ) ) $.
$}
${
  cpneg.h $e wff ( p =p q ) $.
  cpneg $a wff ( ( pneg p ) =p ( pneg q ) ) $.
$}
${
  cpquot.h $e wff ( p =p q ) $.
  cpquot $a wff ( ( pquot p a ) =p ( pquot q a ) ) $.
$}
${
  cpev.h $e wff ( p =p q ) $.
  cpev $a wff ( ( pev p a ) = ( pev q a ) ) $.
$}
${
  cpconst.h $e wff ( a = b ) $.
  cpconst $a wff ( ( pconst a ) =p ( pconst b ) ) $.
$}

$( evaluation is a ring homomorphism, continued: the new signature's
   half.  eval-add/eval-mul above cover padd/pmul. $)
eval-const $a wff ( ( pev ( pconst a ) b ) = a ) $.
eval-x $a wff ( ( pev px a ) = a ) $.
eval-neg $a wff ( ( pev ( pneg p ) a ) = ( - ( pev p a ) ) ) $.

$( the additive group of polynomials: standard ring surface, the unit
   an auditor reads as one line-item. $)
padd-comm $a wff ( ( padd p q ) =p ( padd q p ) ) $.
padd-assoc $a wff ( ( padd ( padd p q ) r ) =p ( padd p ( padd q r ) ) ) $.
padd-rid $a wff ( ( padd p p0 ) =p p ) $.
pneg-inv $a wff ( ( padd p ( pneg p ) ) =p p0 ) $.
pconst0 $a wff ( ( pconst 0 ) =p p0 ) $.

$( constructive division: the polynomial remainder theorem with the
   quotient as a FUNCTION, since the fragment has no existentials --
   pquot p a is the quotient of p by ( x - a ), and the remainder is
   the constant of the evaluation.  This is the kernel of algebraic
   content that stays trusted through the interiorization; an auditor
   checks it against one line of the remainder theorem. $)
pquot-rem $a wff ( p =p ( padd ( pmul ( padd px ( pneg ( pconst a ) ) ) ( pquot p a ) ) ( pconst ( pev p a ) ) ) ) $.

$( the zero-product crux, positive form: cancellation by inverse is
   constructive algebra, no negation layer needed.  The counting
   lemma's propagation step -- the quotient still vanishes at the next
   point because the difference is nonzero -- is exactly this lemma
   applied inside an evaluation.  Proof generated by kgen.py. $)
${
  zp.h1 $e wff ( x /= 0 ) $.
  zp.h2 $e wff ( ( x . y ) = 0 ) $.
  t-zprod $p wff ( y = 0 ) $=
  yf xf fiv f0 fmul f0 yf xf fiv xf yf fmul fmul xf fiv f0 fmul yf xf fiv xf fmul yf fmul xf fiv xf yf fmul fmul yf xf xf fiv fmul yf fmul xf fiv xf fmul yf fmul yf f1 yf fmul xf xf fiv fmul yf fmul f1 yf fmul yf yf t-mul1l eqs f1 xf xf fiv fmul yf xf xf fiv fmul f1 xf zp.h1 muli eqs cmul eqt xf xf fiv fmul xf fiv xf fmul yf xf xf fiv mulc cmul eqt xf fiv xf yf mula eqt xf yf fmul f0 xf fiv zp.h2 t-cmul-r eqt xf fiv t-mul0 eqt $.
$}

$( the first theorem of the algebra layer: root-factor as a corollary.
   When a is a root, the remainder term vanishes -- its constant rewrites
   through the hypothesis and pconst0 to p0, the sum collapses by
   padd-rid, and transitivity through pquot-rem gives the factorization.
   Linear chain, inference form; proof generated by kgen.py. $)
$( evaluation computes on the linear factor: the machine-checked
   meaning of "x - a" inside the opaque signature.  The counting
   lemma's field-arithmetic steps consume exactly this rule.  Proof
   generated by kgen.py. $)
t-lin-eval $p wff ( ( pev ( padd px ( pneg ( pconst a ) ) ) b ) = ( b + ( - a ) ) ) $=
  fpx af fpconst fpneg fpadd bf fpev fpx bf fpev af fpconst fpneg bf fpev fadd bf af fneg fadd fpx af fpconst fpneg bf eval-add fpx bf fpev af fpconst fpneg bf fpev fadd bf af fpconst fpneg bf fpev fadd bf af fneg fadd fpx bf fpev bf af fpconst fpneg bf fpev bf eval-x cadd af fpconst fpneg bf fpev af fneg bf af fpconst fpneg bf fpev af fpconst bf fpev fneg af fneg af fpconst bf eval-neg af fpconst bf fpev af af bf eval-const cneg eqt t-cadd-r eqt eqt $.

${
  rf.h $e wff ( ( pev p a ) = 0 ) $.
  t-rootfactor $p wff ( p =p ( pmul ( padd px ( pneg ( pconst a ) ) ) ( pquot p a ) ) ) $=
  pf fpx af fpconst fpneg fpadd pf af fpquot fpmul pf af fpev fpconst fpadd fpx af fpconst fpneg fpadd pf af fpquot fpmul pf af pquot-rem fpx af fpconst fpneg fpadd pf af fpquot fpmul pf af fpev fpconst fpadd fpx af fpconst fpneg fpadd pf af fpquot fpmul fp0 fpadd fpx af fpconst fpneg fpadd pf af fpquot fpmul pf af fpev fpconst fp0 fpx af fpconst fpneg fpadd pf af fpquot fpmul pf af fpev fpconst f0 fpconst fp0 pf af fpev f0 rf.h cpconst pconst0 ptrt cpaddr fpx af fpconst fpneg fpadd pf af fpquot fpmul padd-rid ptrt ptrt $.
$}


$( -----------------------------------------------------------------------
   the enumeration layer: a finite field's cardinality IS its
   enumeration.  el indexes the field elements by nats; idx is the
   section, making surjectivity constructive (no existentials needed).
   Nonrepetition is stated positively as inequality, because the
   contrapositive form would need a negation layer the fragment
   deliberately lacks -- an auditor reads it as "the enumeration does
   not repeat below q".  The iterated product fold pprod is the
   counting engine: pprod n is the product of the linear factors of
   the first n enumerated elements, defined by the recursion equations
   below, which are definitions in auditor reading.
   -----------------------------------------------------------------------
$)
fel   $a fq ( el n ) $.
nidx  $a nat ( idx x ) $.
fpprod $a pl ( pprod n ) $.

el-sect $a wff ( ( el ( idx x ) ) = x ) $.
idx-bnd $a wff ( nle ( sc ( idx x ) ) qn ) $.
el-inj $a wff ( ( nle ( sc ( m nadd ( sc k ) ) ) qn ) -> ( ( ( el ( m nadd ( sc k ) ) ) + ( - ( el m ) ) ) /= 0 ) ) $.

$( congruence surface for the nonrepetition proof, in reified
   nested-implication form so chains can carry hypotheses through with
   syl -- same mathematical content as inference-form congruence,
   chosen so object-level lifting stays uniform. $)
cel   $a wff ( ( m =n n ) -> ( ( el m ) = ( el n ) ) ) $.
cpev2 $a wff ( ( a = b ) -> ( ( pev p a ) = ( pev p b ) ) ) $.
cnlel $a wff ( ( m =n k ) -> ( ( nle m n ) -> ( nle k n ) ) ) $.

$( inequality is symmetric, and nonzero is closed under multiplication.
   Both are positive-primitive facts here: the fragment's /= has no
   introduction rules, so these are trusted surface -- one line each,
   the auditor reads them as "inequality is symmetric" and "a field
   has no zero divisors". $)
neqsym $a wff ( ( x /= y ) -> ( y /= x ) ) $.
zprodi $a wff ( ( x /= 0 ) -> ( ( y /= 0 ) -> ( ( x . y ) /= 0 ) ) ) $.

pprod-z $a wff ( ( pprod ze ) =p ( pconst 1 ) ) $.
pprod-s $a wff ( ( pprod ( sc n ) ) =p ( pmul ( pprod n ) ( padd px ( pneg ( pconst ( el n ) ) ) ) ) ) $.

$( cPR: the nonrepetition class.  Membership at n means the product of
   the first n linear factors evaluates nonzero at every enumeration
   point at or past index n -- the exact engine the divisibility
   induction consumes.  The point index is written n nadd k so the
   ordering is arithmetic rather than quantified; the bound is
   semantically necessary because unbounded nonrepetition is false in
   a finite field. $)
ccPR  $a cls cPR $.
cpr-ii $a wff ( ( ( nle ( sc ( n nadd k ) ) qn ) -> ( ( pev ( pprod n ) ( el ( n nadd k ) ) ) /= 0 ) ) -> ( memn n cPR ) ) $.
cpr-ei $a wff ( ( memn n cPR ) -> ( ( nle ( sc ( n nadd k ) ) qn ) -> ( ( pev ( pprod n ) ( el ( n nadd k ) ) ) /= 0 ) ) ) $.


$( TRUSTED -- Dvir's paper steps, stated as hypothesis-shaped axioms over
   the opaque signature, now with precise degree: `plt` is gone, and
   "degree < q" means what it says -- ( nle ( sc ( deg p ) ) qn ).  An
   auditor can check these against the paper; before the nat sort they
   were uninterpreted.  The induction machinery is what would turn them
   into theorems.

   1. Vanishing lemma: a polynomial of degree < q that vanishes on all
      of F_q is the zero polynomial.  (Stated univariately: `vanishes p`
      quantifies over the fragment's one fq sort.) $)
${
  kv.h1 $e wff ( nle ( sc ( deg p ) ) qn ) $.
  kv.h2 $e wff ( vanishes p ) $.
  k-vanish $a wff ( p =p p0 ) $.
$}

$(   2. Degree of the top homogeneous part does not exceed the total
      degree -- the monotonicity step the contradiction uses. $)
${
  kh.h $e wff ( nle ( sc ( deg p ) ) qn ) $.
  k-hom-deg $a wff ( nle ( sc ( deg ( phom p ) ) ) qn ) $.
$}

$(   3. The remaining two steps of the paper -- restricting g to a line
      (g(x+tb) is a univariate polynomial in t of degree <= deg g, so its
      leading coefficient is the top form evaluated at b) and the
      monomial dimension count binom(q+n-1,n) -- need a tuple/nat sort
      to state at all and are left as comments, not fake axioms. $)

$( What IS proved from the trusted signature.  First the primitive that
   `vanishes` denotes: vanishing at every field element means every
   evaluation is zero. $)
${
  vz.h $e wff ( vanishes p ) $.
  k-van-ev $a wff ( ( pev p a ) = 0 ) $.
$}

$( proved: sums of vanishing polynomials vanish -- the closure the
   linear-algebra step (the zero set of the solution space) rests on.
   Path: eval-add, then both evaluations collapse to 0, then 0+0 = 0. $)
${
  t-evp.h1 $e wff ( vanishes p ) $.
  t-evp.h2 $e wff ( vanishes q ) $.
  t-evp $p wff ( ( pev ( padd p q ) a ) = 0 ) $=
    pf qf fpadd af fpev f0 f0 fadd f0
    pf qf fpadd af fpev f0 qf af fpev fadd f0 f0 fadd
    pf qf fpadd af fpev pf af fpev qf af fpev fadd f0 qf af fpev fadd
    pf qf af eval-add
    pf af fpev f0 qf af fpev
    pf af t-evp.h1 k-van-ev
    cadd
    eqt
    qf af fpev f0 f0
    qf af t-evp.h2 k-van-ev
    t-cadd-r
    eqt
    f0 t-add0l
    eqt $.
$}
