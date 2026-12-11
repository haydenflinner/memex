# Banned words

Adopted 2026-11-21 (Hayden) for all Nina prose: docs, spec text, `.memex`
and prose cards, lesson pages, market cards, commit messages and
reports. Adapted from `latex-math-writing/references/banned-words.md`
in *Mathematics Paper Skills* by Scott Armstrong and Amélie Loher
(https://github.com/amelieloher/math-paper-skills), licensed CC BY 4.0
(https://creativecommons.org/licenses/by/4.0/). Changes: the scope is
Nina prose instead of a LaTeX paper; a Nina section on names of real
things was added; the check runs through `ste_check.py`.

The ban covers every inflected form (plural, past tense, participle,
adverb) unless an entry says otherwise.

Do not swap a banned word for a synonym of the same kind. Say what is
meant: name the estimate, the quantity, the step, the card, the op or
the comparison.

## Absolute

**ledger** and **certificate** are banned in prose in every form:
ledger(s); certificate(s), certify, certifies, certified, certification.

## List

A qualifier in parentheses limits the ban to that use. An entry without
one is banned in every sense.

- bridge / bridging (figurative)
- budget
- certificate / certifies
- champion (verb)
- clock (figurative)
- collar
- comprehensive (as filler)
- consumer
- crank / crank out
- cutting-edge
- deep dive
- delve
- driver / drivers / driving (figurative)
- extinction
- foster
- game-changer
- gap (any sense; "the spectral gap" only as a fixed technical term)
- garner
- gate / gating / gatekeeper
- groundbreaking (as filler)
- harness (verb)
- holistic
- illuminate
- intricate
- landscape (figurative)
- ledger
- lens (figurative)
- leverage (verb or noun)
- marching (figurative)
- multifaceted
- navigate (figurative)
- no go / no-go
- nuanced
- panorama
- paradigm / paradigm shift
- pivotal
- producer
- ridge
- robustly
- schedule
- seamless / seamlessly
- shed light on (as filler)
- showcase
- spearhead
- state-of-the-art
- synergy
- tapestry
- toolkit
- transformative
- under the hood
- underpins
- underscore / underscores
- unlock
- unprecedented
- workhorse

## Names of real things in Nina

Some banned words are also names in Nina's code or UI. A name is not
prose: write it in code font and it stays (`set_op_budget`, the `lens`
picker, the `gatekeeper` persona file, the ledger card `d99174e7`).
In running prose, say what the thing does instead:

| name in code | in prose |
|---|---|
| op budget (`set_op_budget`) | the op limit, the ops a run may take |
| the market's ledger card | the payments card |
| Devin workhorses | Devin workers |
| the gatekeeper / the GPU gate | the release checker / the no-WebGPU screen |
| a lens (UI) | the code view, the prose view (name the view) |
| build-lock "gate" | the lock, the queue |

Renaming the code names themselves is a separate decision, made one at
a time with their readers checked.

## Check

`python3 .claude/skills/ste80-humanizer/scripts/ste_check.py <file>`
reports every banned word in prose as `banned-word` (code spans and
code blocks are skipped). Judge every hit: absolute and unqualified
entries go; a qualified entry goes when it is used in the banned sense.

## Changing the list

Add or remove words only on Hayden's instruction, and keep this list
and `BANNED` in `ste_check.py` in step.
