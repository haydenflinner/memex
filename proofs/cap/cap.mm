$( -----------------------------------------------------------------------
   cap.mm -- the attenuation algebra, machine-checked.

   What this fragment proves: no iterated meet-chain exceeds any of
   its components.  That is the whole content of "amplification is
   impossible by construction" for lit/cap/1 tokens: rights narrow by
   intersection, scope by unification, expiry and use count by minimum
   -- four meet-semilattices, one abstract theorem covers each.  A
   capability chain's effective constraint is a fold of meets over its
   blocks.  t-noamp proves the fold bounded by the root; t-noampcomp
   strengthens it to every component block: a chain of length ( sc k )
   nadd n -- the constructive form of "strictly longer than k" in a
   fragment without disjunction or existentials -- is bounded by its
   k-th caveat block, so every attenuation in the chain constrains the
   result, not only the first.

   What this fragment does NOT prove, honestly: that the Rust verifier
   computes this fold (implementation fidelity -- covered by the
   negative tests in host/seal/src/cap.rs); that signatures bind blocks
   to keys (cryptography, out of metamath scope); that the concrete
   dimensions are meets (the audit surface asserts the fold steps in
   le-form directly -- an auditor checks the three fold axioms against
   the recursion equations fold(ze) = root, fold(sc n) = fold(n) meet
   comp(n), each of which is exactly what a meet-lower-bound gives),
   and nat-equality substitution inside fold (lefoldc -- equal lengths
   index the same lattice element).  The equality + addition layer is
   the standard nat algebra, shared in shape with kakeya.mm and audited
   there.

   The nat prelude is shared in shape with kakeya.mm, duplicated because
   metamath artifacts are standalone and audit readings self-contained.
   -----------------------------------------------------------------------
$)

$c wff ( ) nat ze sc cls -> memn lat le fold comp root mt cNA =n nadd cRi cRs cNAK $.
$v m n k G P Q W $.
mf $f nat m $. nf $f nat n $. kf $f nat k $. Gf $f cls G $.
wP $f wff P $. wQ $f wff Q $. wW $f wff W $.

nze $a nat ze $.
nsc $a nat ( sc n ) $.

$( the classical fragment: implication + K/S/mp, idi/syl transcribed
   from mucore.mm as in kakeya. $)
wim   $a wff ( P -> Q ) $.
ax-1 $a wff ( P -> ( Q -> P ) ) $.
ax-2 $a wff ( ( P -> ( Q -> W ) ) -> ( ( P -> Q ) -> ( P -> W ) ) ) $.
${
  mp.p $e wff P $.
  mp.maj $e wff ( P -> Q ) $.
ax-mp $a wff Q $.
$}
idi $p wff ( P -> P ) $=
  wP wP wP wim wim wP wP wim wP wP ax-1 wP wP wP wim wP wim wim wP wP wP wim wim wP wP wim wim wP wP wP wim ax-1 wP wP wP wim wP ax-2 ax-mp ax-mp $.
${
  syl.1 $e wff ( P -> Q ) $.
  syl.2 $e wff ( Q -> W ) $.
syl $p wff ( P -> W ) $=
  wP wQ wim wP wW wim syl.1 wP wQ wW wim wim wP wQ wim wP wW wim wim wQ wW wim wP wQ wW wim wim syl.2 wQ wW wim wP ax-1 ax-mp wP wQ wW ax-2 ax-mp ax-mp $.
$}

$( class induction over nats, same pattern as kakeya. $)
wmemn $a wff ( memn n G ) $.
${
  nind.z $e wff ( memn ze G ) $.
  nind.s $e wff ( ( memn m G ) -> ( memn ( sc m ) G ) ) $.
nind $a wff ( memn n G ) $.
$}

$( -----------------------------------------------------------------------
   the nat equality + addition layer, ported from kakeya.mm.  The cap
   algebra needs addition for exactly one reason: "every component
   block bounds the fold" quantifies over positions inside the chain
   length, and this fragment has no disjunction or existentials -- so
   the quantification is expressed constructively as length = ( sc k )
   nadd j, the addition form IS the statement.  The two induction
   theorems' proof bodies transfer verbatim because the terminal names
   are shared with kakeya.
   -----------------------------------------------------------------------
$)
nnadd $a nat ( m nadd n ) $.
weqn  $a wff ( m =n n ) $.
neqi  $a wff ( n =n n ) $.
cnsi  $a wff ( ( m =n n ) -> ( ( sc m ) =n ( sc n ) ) ) $.
ntri  $a wff ( ( m =n n ) -> ( ( n =n k ) -> ( m =n k ) ) ) $.
nsymi $a wff ( ( m =n n ) -> ( n =n m ) ) $.
cnaddl $a wff ( ( m =n n ) -> ( ( m nadd k ) =n ( n nadd k ) ) ) $.
cnaddr $a wff ( ( m =n n ) -> ( ( k nadd m ) =n ( k nadd n ) ) ) $.
naddz $a wff ( ( ze nadd n ) =n n ) $.
nadds $a wff ( ( ( sc m ) nadd n ) =n ( sc ( m nadd n ) ) ) $.

ccRi $a cls cRi $.
cri-ii $a wff ( ( ( n nadd ze ) =n n ) -> ( memn n cRi ) ) $.
cri-ei $a wff ( ( memn n cRi ) -> ( ( n nadd ze ) =n n ) ) $.
ccRs $a cls cRs $.
crs-ii $a wff ( ( ( m nadd ( sc n ) ) =n ( sc ( m nadd n ) ) ) -> ( memn m cRs ) ) $.
crs-ei $a wff ( ( memn m cRs ) -> ( ( m nadd ( sc n ) ) =n ( sc ( m nadd n ) ) ) ) $.

t-naddze $p wff ( ( n nadd ze ) =n n ) $=
  nf ccRi wmemn nf nze nnadd nf weqn mf nf ccRi nze nze nnadd nze weqn nze ccRi wmemn nze naddz nze cri-ii ax-mp mf ccRi wmemn mf nsc nze nnadd mf nsc weqn mf nsc ccRi wmemn mf ccRi wmemn mf nze nnadd nsc mf nsc weqn mf nsc nze nnadd mf nsc weqn mf ccRi wmemn mf nze nnadd mf weqn mf nze nnadd nsc mf nsc weqn mf cri-ei mf nze nnadd mf cnsi syl mf nsc nze nnadd mf nze nnadd nsc weqn mf nze nnadd nsc mf nsc weqn mf nsc nze nnadd mf nsc weqn wim mf nze nadds mf nsc nze nnadd mf nze nnadd nsc mf nsc ntri ax-mp syl mf nsc cri-ii syl nind nf cri-ei ax-mp $.
t-naddsr $p wff ( ( m nadd ( sc n ) ) =n ( sc ( m nadd n ) ) ) $=
  mf ccRs wmemn mf nf nsc nnadd mf nf nnadd nsc weqn mf mf ccRs nze nf nsc nnadd nze nf nnadd nsc weqn nze ccRs wmemn nf nsc nze nf nnadd nsc weqn nze nf nsc nnadd nze nf nnadd nsc weqn nze nf nnadd nsc nf nsc weqn nf nsc nze nf nnadd nsc weqn nze nf nnadd nf weqn nze nf nnadd nsc nf nsc weqn nf naddz nze nf nnadd nf cnsi ax-mp nze nf nnadd nsc nf nsc nsymi ax-mp nze nf nsc nnadd nf nsc weqn nf nsc nze nf nnadd nsc weqn nze nf nsc nnadd nze nf nnadd nsc weqn wim nf nsc naddz nze nf nsc nnadd nf nsc nze nf nnadd nsc ntri ax-mp ax-mp nze nf crs-ii ax-mp mf ccRs wmemn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn mf nsc ccRs wmemn mf ccRs wmemn mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn mf ccRs wmemn mf nf nsc nnadd nsc mf nf nnadd nsc nsc weqn mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf ccRs wmemn mf nf nsc nnadd mf nf nnadd nsc weqn mf nf nsc nnadd nsc mf nf nnadd nsc nsc weqn mf nf crs-ei mf nf nsc nnadd mf nf nnadd nsc cnsi syl mf nsc nf nsc nnadd mf nf nsc nnadd nsc weqn mf nf nsc nnadd nsc mf nf nnadd nsc nsc weqn mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn wim mf nf nsc nadds mf nsc nf nsc nnadd mf nf nsc nnadd nsc mf nf nnadd nsc nsc ntri ax-mp syl mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn wim mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn wim mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn wim mf nsc nf nnadd nsc mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn mf nsc nf nnadd mf nf nnadd nsc weqn mf nsc nf nnadd nsc mf nf nnadd nsc nsc weqn mf nf nadds mf nsc nf nnadd mf nf nnadd nsc cnsi ax-mp mf nsc nf nnadd nsc mf nf nnadd nsc nsc nsymi ax-mp mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn ax-1 ax-mp mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn wim wim mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn wim mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn wim wim mf nsc nf nsc nnadd mf nf nnadd nsc nsc mf nsc nf nnadd nsc ntri mf nsc nf nsc nnadd mf nf nnadd nsc nsc weqn mf nf nnadd nsc nsc mf nsc nf nnadd nsc weqn mf nsc nf nsc nnadd mf nsc nf nnadd nsc weqn ax-2 ax-mp ax-mp syl mf nsc nf crs-ii syl nind mf nf crs-ei ax-mp $.

$( -----------------------------------------------------------------------
   the lattice layer.  `le` is the lattice order primitive; the trusted
   surface is transitivity plus the two fold facts, and nothing else the
   theorem uses.  lemtl is stated for audit completeness -- it is the
   fact that makes the fold axioms sound -- even though the induction
   consumes the fold facts directly.
   -----------------------------------------------------------------------
$)
$v a b c $.
la $f lat a $. lb $f lat b $. lc $f lat c $.

wle $a wff ( le a b ) $.
lfold $a lat ( fold n ) $.
lcomp $a lat ( comp n ) $.
lroot $a lat root $.

letr  $a wff ( ( le a b ) -> ( ( le b c ) -> ( le a c ) ) ) $.
lemtl $a wff ( le ( a mt b ) a ) $.

$( the fold facts: ze-case is the root itself, sc-case is bounded by the
   previous fold because the fold at sc n is the meet of fold n with the
   next caveat block, and a meet never exceeds its left factor (lemtl). $)
foldz $a wff ( le ( fold ze ) root ) $.
folds $a wff ( le ( fold ( sc n ) ) ( fold n ) ) $.

$( the right-factor meet fact: the fold at sc n is fold n meet comp n,
   so it is bounded by comp n as well -- the other lower bound of the
   same meet, same audit surface as folds. $)
foldsr $a wff ( le ( fold ( sc n ) ) ( comp n ) ) $.

$( substitution of nat-equal lengths inside a le-bound: fold is a
   function of the length, so equal lengths index the same lattice
   element and a bound on one is a bound on the other.  The only
   equality-substitution the lattice layer needs. $)
lefoldc $a wff ( ( m =n n ) -> ( ( le ( fold n ) c ) -> ( le ( fold m ) c ) ) ) $.


$( cNA: the no-amplification class -- nats whose fold is bounded by the
   root. $)
ccNA $a cls cNA $.
cna-ii $a wff ( ( le ( fold n ) root ) -> ( memn n cNA ) ) $.
cna-ei $a wff ( ( memn n cNA ) -> ( le ( fold n ) root ) ) $.

$( cNAK: the per-component class -- chain lengths whose fold is bounded
   by comp k.  k stays free in the pair, as in kakeya's cRs: the class
   is the intersection over all k, and the proof is uniform in k. $)
ccNAK $a cls cNAK $.
cnak-ii $a wff ( ( le ( fold ( ( sc k ) nadd n ) ) ( comp k ) ) -> ( memn n cNAK ) ) $.
cnak-ei $a wff ( ( memn n cNAK ) -> ( le ( fold ( ( sc k ) nadd n ) ) ( comp k ) ) ) $.


$( -----------------------------------------------------------------------
   THE THEOREM: no amplification.  For every chain length n, the fold of
   meets over the chain's blocks is bounded by the root -- whatever the
   attenuated token grants, the root already granted.  z is the ze-case
   fold fact; s chains the induction hypothesis through transitivity
   with the sc-case fold fact.  Proof generated by cgen.py.
   -----------------------------------------------------------------------
$)
t-noamp $p wff ( le ( fold n ) root ) $=
  nf ccNA wmemn nf lfold lroot wle mf nf ccNA nze lfold lroot wle nze ccNA wmemn foldz nze cna-ii ax-mp mf ccNA wmemn mf nsc lfold lroot wle mf nsc ccNA wmemn mf ccNA wmemn mf lfold lroot wle mf nsc lfold lroot wle mf cna-ei mf nsc lfold mf lfold wle mf lfold lroot wle mf nsc lfold lroot wle wim mf folds mf nsc lfold mf lfold lroot letr ax-mp syl mf nsc cna-ii syl nind nf cna-ei ax-mp $.

$( -----------------------------------------------------------------------
   THE STRENGTHENED THEOREM: per-component no-amplification.  Every
   block in the chain bounds the fold, not just the root: a chain of
   length ( sc k ) nadd n -- the constructive form of "strictly longer
   than k" in a disjunction-free fragment -- has its effective
   constraint bounded by its k-th caveat block.  z rewrites ( sc k
   )+ze to sc k through t-naddze and applies the right-meet fact
   foldsr through the substitution axiom lefoldc; s chains the fold
   monotonicity through the induction hypothesis and rewrites the
   right-successor through t-naddsr.  Proof generated by cgen.py
   (`python3 cgen.py noampcomp`).
   -----------------------------------------------------------------------
$)
t-noampcomp $p wff ( le ( fold ( ( sc k ) nadd n ) ) ( comp k ) ) $=
  nf ccNAK wmemn kf nsc nf nnadd lfold kf lcomp wle mf nf ccNAK kf nsc nze nnadd lfold kf lcomp wle nze ccNAK wmemn kf nsc lfold kf lcomp wle kf nsc nze nnadd lfold kf lcomp wle kf foldsr kf nsc nze nnadd kf nsc weqn kf nsc lfold kf lcomp wle kf nsc nze nnadd lfold kf lcomp wle wim kf nsc t-naddze kf nsc nze nnadd kf nsc kf lcomp lefoldc ax-mp ax-mp nze kf cnak-ii ax-mp mf ccNAK wmemn kf nsc mf nsc nnadd lfold kf lcomp wle mf nsc ccNAK wmemn mf ccNAK wmemn kf nsc mf nnadd lfold kf lcomp wle kf nsc mf nsc nnadd lfold kf lcomp wle mf kf cnak-ei kf nsc mf nnadd lfold kf lcomp wle kf nsc mf nnadd nsc lfold kf lcomp wle kf nsc mf nsc nnadd lfold kf lcomp wle kf nsc mf nnadd nsc lfold kf nsc mf nnadd lfold wle kf nsc mf nnadd lfold kf lcomp wle kf nsc mf nnadd nsc lfold kf lcomp wle wim kf nsc mf nnadd folds kf nsc mf nnadd nsc lfold kf nsc mf nnadd lfold kf lcomp letr ax-mp kf nsc mf nsc nnadd kf nsc mf nnadd nsc weqn kf nsc mf nnadd nsc lfold kf lcomp wle kf nsc mf nsc nnadd lfold kf lcomp wle wim kf nsc mf t-naddsr kf nsc mf nsc nnadd kf nsc mf nnadd nsc kf lcomp lefoldc ax-mp syl syl mf nsc kf cnak-ii syl nind nf kf cnak-ei ax-mp $.
