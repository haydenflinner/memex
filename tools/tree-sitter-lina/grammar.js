/**
 * tree-sitter grammar for Mimas.
 *
 * Deliberately more permissive than mimas/crates/parse: newlines are
 * whitespace (the real parser uses them to end statements and disarm
 * infix), juxtaposition applies without the same-line rule, and the
 * contextual words (`check`, `unit`, `axis`, `needs`, `opp`, `space`,
 * `notation`, `macro`, `with`, `table`, `query`, `datalog`, `data`)
 * open their decl/literal shapes ahead of being plain identifiers.
 * The goal is a search/navigation tree: every fn/const/struct/enum/
 * impl/use/pact/check reachable as a named node, not a bytecode spec.
 */

const opGlyph = (...cs) => cs.map((c) => (c.length === 1 ? c : c));

const IDENT_START = /[\p{L}_←-⇿⌀-⍏⎀-⏿■-◿☀-➿⟰-⟿⤀-⥿⬀-⯿🀄-🫿]/u;
const IDENT_CONT =
  /[\p{L}\p{N}_←-⇿⌀-⍏⎀-⏿■-◿☀-➿⟰-⟿⤀-⥿⬀-⯿🀄-🫿️‍]/u;

module.exports = grammar({
  name: 'lina',

  // `identifier` is the word token: keywords that match its shape
  // (`fn`, `let`, ...) win where the grammar expects them, and stay
  // names everywhere else. Contextual words (`check`, `unit`, ...) are
  // plain identifiers too — they never become reserved tokens.
  word: ($) => $.identifier,

  extras: ($) => [/[\s]/, $.comment, $.prose_island],

  conflicts: ($) => [
    // `f (x)` — call on the tuple, or grouping then juxtapose? The real
    // parser reads the call; GLR keeps both and we prefer the call via
    // dynamic precedence.
    [$.call_expression, $.parenthesized_expression],
    // `a | b` — bitwise or, or the start of a `|x|` closure tail
    [$.binary_expression, $.closure],
    // `{` after an expression: struct literal vs a following block
    [$.struct_literal, $.block],
    // `{ k:` at expr start: record literal vs block; `{ x }` reads as
    // the block that yields x, `{ x, y }` as the record
    [$.record_literal, $.block],
    [$.expression, $.record_field],
    // `{ e }` — the e is the block's yield (preferred) or a stmt
    [$.expression_statement, $.block],
    [$.literal, $.record_field],
    // `T (a, b)` in pattern position: tuple variant vs tuple pattern
    [$.tuple_variant_pattern, $.tuple_pattern],
    // `p | q` in patterns vs an or-pattern
    [$.pattern],
    // `| p |` — a closure's param list vs `p | q` or-patterns
    [$.binding, $.or_pattern],
    // an identifier expression head vs a declaration's name
    [$.identifier, $.expression],
    // `x ? y` — `x?` postfix then `y`, or `x ?.` `x ?[` access
    [$.expression],
    // use-path segments
    [$._use_import],
    // `impl P for T` vs `impl T`: the second ident
    [$.impl_block],
    // `a::b {` — a path expr then a block, or a struct literal
    [$.struct_literal, $.expression],
    // `[f (x, y)]` — `(x,y)` is f's args or the next element's tuple
    [$.argument, $.tuple_literal],
    [$.argument, $.parenthesized_expression],
    // `[a | x]` — bitwise `a | x` or the `|`-opening of a closure
    [$.literal_pattern, $.literal],
    [$.pattern, $.type_path, $.expression],
    [$.type_path, $.expression],
    [$.type_path, $.expression, $.struct_literal],
    // `[e for x in xs]` — the `for`/`if` clauses share their heads
    // with for/if expressions; they split only at `{` vs `]`
    [$.for_clause, $.for_expression],
    [$.if_clause, $.if_expression],
    // `[a[x] for …]` — `a`'s index, or `a` + a nested comprehension
    [$.index_expression, $.array_literal],
    // contextual words — decl head or plain identifier
    [$.contextual_identifier, $.unit_declaration],
    [$.contextual_identifier, $.axis_declaration],
    [$.contextual_identifier, $.needs_declaration],
    [$.contextual_identifier, $.opp_declaration],
    [$.contextual_identifier, $.space_declaration],
    [$.contextual_identifier, $.notation_declaration],
    [$.contextual_identifier, $.subscript_item],
    [$.contextual_identifier, $.data_source],
    [$.contextual_identifier, $.table_literal],
    [$.contextual_identifier, $.query_literal],
    [$.contextual_identifier, $.datalog_literal],
    // `not x` — a unary op, or `not` the value then `x`
    [$.contextual_identifier, $.unary_expression],
    [$.contextual_identifier, $.collect_expression],
    // `with x = …` — a with-expression, or `with` the value
    [$.contextual_identifier, $.with_expression],
  ],

  rules: {
    source_file: ($) => repeat($._statement),

    _statement: ($) =>
      choice(
        $._item,
        $.let_statement,
        $.module_statement,
        $.unit_declaration,
        $.axis_declaration,
        $.needs_declaration,
        $.opp_declaration,
        $.space_declaration,
        $.notation_declaration,
        $.check_statement,
        $.macro_declaration,
        $.assignment_statement,
        $.expression_statement,
      ),

    // glued `!` shared by `x!` unwrap and `name!(…)` macro heads —
    // one rule so both shift the same symbol
    _bang: ($) => token.immediate(prec(2, '!')),

    // `a | b` infix and `a || b` — always written spaced; a glued
    // `|x` is a closure opening, never an infix
    _bar: ($) => token(seq('|', /[ \t\n]/)),
    _barbar: ($) => token(seq('||', /[ \t\n]/)),

    // ---------- trivia ----------

    // one token, not a choice of two — an extra wrapping aux tokens
    // can't reduce at EOF under tree-sitter
    comment: ($) =>
      token(
        choice(
          seq('//', /[^\n]*/),
          seq('/*', /([^*]|\*[^/])*/, '*/'),
        ),
      ),

    // A ``` fence line and everything up to its closing ``` line —
    // one node per island, mirroring ProseIsland in the real lexer.
    // Fences may sit indented (inside enum bodies etc.), so content
    // lines are every line that does not open with space* + ``` —
    // expressed as a union since the regex has no lookahead. (A ```
    // mid-line would also open one — in practice it never appears.)
    prose_island: ($) =>
      token(
        seq(
          /[ \t]*```[^\n]*\n/,
          repeat(
            choice(
              // a line whose first non-space char is not a backtick
              /[ \t]*[^` \t\n][^\n]*\n?/,
              // `` ` `` and ``` `` ``` content lines, never ``` fences
              /[ \t]*`[^\n`][^\n]*\n?/,
              /[ \t]*``[^\n`][^\n]*\n?/,
              /[ \t]*\n/,
            ),
          ),
          /[ \t]*```[ \t]*\n?/,
        ),
      ),

    // ---------- items ----------

    _item: ($) =>
      choice(
        $.function_item,
        $.subscript_item,
        $.struct_declaration,
        $.enum_declaration,
        $.impl_block,
        $.pact_declaration,
        $.const_declaration,
        $.use_declaration,
      ),

    attribute: ($) => prec.right(seq("@", $.identifier, optional($._tag_args))),
    _tag_args: ($) => seq("(", repeat(choice($.string, /[^()"]+/, $._tag_args)), ")"),

    function_item: ($) =>
      seq(
        optional('pub'),
        choice('fn', seq('multi', 'fn'), 'method'),
        field('name', $.identifier),
        field('type_parameters', optional($.type_parameters)),
        field('parameters', $.parameters),
        field('return_type', optional(seq('->', $._type))),
        field('where', optional($.where_clause)),
        repeat($.attribute),
        field('body', $.block),
      ),

    subscript_item: ($) =>
      seq(
        optional('pub'), 'subscript',
        optional(field('name', $.identifier)),
        optional($.type_parameters), field('parameters', $.parameters),
        optional(seq('->', field('return_type', $._type))),
        repeat($.attribute),
        field('body', choice(prec(3, $.accessor_body), $.block)),
      ),

    accessor_body: ($) => seq('{', repeat1($.accessor_arm), '}'),
    accessor_arm: ($) => seq(
      field('kind', choice('get', 'set', 'inout', 'remove')),
      field('body', $.block), optional(';'),
    ),

    notation_declaration: ($) =>
      seq(
        optional('pub'),
        'notation',
        field('name', $.identifier),
        field('parameters', $.parameters),
        field('return_type', optional(seq('->', $._type))),
        field('body', $.block),
      ),

    type_parameters: ($) =>
      seq('<', commaSep1($.type_parameter), '>'),

    type_parameter: ($) =>
      seq(
        $.identifier,
        optional(seq(':', sep1($.identifier, '+'))),
      ),

    where_clause: ($) => seq('where', commaSep1($._expression)),

    parameters: ($) => seq('(', commaSep($.binding), optional(','), ')'),

    binding: ($) =>
      seq(
        field('pattern', $.pattern),
        optional(seq(':', field('type', $._type))),
        optional(seq('=', field('default', $._expression))),
      ),

    struct_declaration: ($) =>
      seq(
        optional('pub'),
        'struct',
        field('name', $.identifier),
        field('type_parameters', optional($.type_parameters)),
        repeat($.attribute),
        '{',
        repeat(seq($.field_declaration, optional(","))),
        '}',
      ),

    field_declaration: ($) =>
      seq(
        optional('pub'),
        field('name', choice($.identifier, $.integer)),
        ':',
        field('type', $._type),
        optional(seq("=", field("default", $._expression))), repeat($.attribute),
      ),

    enum_declaration: ($) =>
      seq(
        optional('pub'),
        'enum',
        field('name', $.identifier),
        field('type_parameters', optional($.type_parameters)),
        repeat($.attribute),
        '{',
        commaSep($.enum_member),
        optional(','),
        '}',
      ),

    enum_member: ($) =>
      seq(
        field('name', $.identifier),
        optional(
          choice(
            seq('(', commaSep1($._type), ')'),
            seq('{', commaSep($.field_declaration), '}'),
            // `Spades "♠"` — a member carrying its glyph
            $.string,
          ),
        ),
      ),

    impl_block: ($) =>
      seq(
        optional('pub'),
        'impl',
        choice(
          seq(optional(seq(field('pact', $.identifier), 'for')), field('target', $.identifier)),
        ),
        optional(seq('via', $.identifier)),
        repeat($.attribute),
        // `impl P for T via V` may stand alone — the `via` names an
        // existing impl and no body follows
        optional(seq('{', repeat($._item), '}')),
      ),

    pact_declaration: ($) =>
      seq(
        optional('pub'),
        'pact',
        field('name', $.identifier),
        optional(seq(':', sep1($.identifier, '+'))),
        '{',
        repeat(choice($.pact_fn, $.pact_const, $.law_declaration)),
        '}',
      ),

    // `fn f(x: int) -> int;` (decl) or with a default body
    pact_fn: ($) =>
      seq(
        optional('pub'),
        'fn',
        field('name', $.identifier),
        field('parameters', $.parameters),
        field('return_type', optional(seq('->', $._type))),
        choice(';', field('body', $.block)),
      ),

    pact_const: ($) =>
      seq('const', field('name', $.identifier), ':', field('type', $._type), ';'),

    // `check <expr>` inside a pact is a law: `check name: <expr>` or
    // `check <expr>` — the body is opaque to us either way.
    law_declaration: ($) => $.check_statement,

    const_declaration: ($) =>
      seq(
        optional('pub'),
        'const',
        field('name', $.pattern),
        optional(seq(':', field('type', $._type))),
        repeat($.attribute),
        '=',
        field('value', $._expression),
        optional(';'),
      ),

    use_declaration: ($) =>
      choice(
        // `embed "page";` -- the page's whole content at this spot
        seq(
          'embed',
          field('page', $.string),
          optional(seq('granting', '{', commaSep($.identifier), '}')),
          optional(';'),
        ),
        $._use_import,
      ),

    _use_import: ($) =>
      seq(
        optional('pub'),
        'use',
        choice(
          seq(
            field('path', sep1($.identifier, '::')),
            choice(
              seq('::', '{', commaSep($.identifier), '}'),
              seq('::', '*'),
              seq('::', field('item', $.identifier)),
              seq(),
            ),
          ),
          seq(
            field('page', $.string),
            optional(seq('granting', '{', commaSep($.identifier), '}')),
          ),
        ),
        optional(';'),
      ),

    // ---------- statements ----------

    let_statement: ($) =>
      seq(
        'let',
        optional('mut'),
        field('name', $.pattern),
        optional(seq(':', field('type', $._type))),
        '=',
        field('value', $._expression),
        optional(seq('else', field('else', $._expression))),
        optional(';'),
      ),

    module_statement: ($) => seq('module', $.identifier, optional(';')),

    unit_declaration: ($) =>
      seq(
        'unit',
        field('name', $.identifier),
        optional(seq('=', $.unit_spec)),
        optional(';'),
      ),

    // `= 3mi`, `= 1852 m/h`, `= 1 m/s^2` — the real parser collects
    // same-line quantity tokens and validates them as a unit spec; one
    // token to the end of the line (or `;`) is the same span.
    unit_spec: ($) => token(/[^\n;]+/),

    axis_declaration: ($) =>
      seq(
        'axis',
        field('name', $.identifier),
        '(',
        field('negative', $.identifier),
        ',',
        field('positive', $.identifier),
        ')',
        optional(';'),
      ),

    needs_declaration: ($) =>
      seq('needs', '{', commaSep($.identifier), '}', optional(';')),

    opp_declaration: ($) =>
      seq(
        'opp',
        field('name', $.identifier),
        '{',
        commaSep(seq($.identifier, optional($.string))),
        optional(','),
        '}',
        optional(';'),
      ),

    space_declaration: ($) =>
      seq(
        'space',
        field('name', $.identifier),
        '{',
        commaSep($.field_declaration),
        optional(','),
        '}',
        optional(';'),
      ),

    check_statement: ($) =>
      seq('check', field('expression', $._expression), optional(';')),

    // `macro name (…) {…}` / `macro name {…}` — the template is raw
    // token soup; we read braces balanced.
    macro_declaration: ($) =>
      seq(
        'macro',
        field('name', $.identifier),
        optional($.macro_pattern),
        field('template', $.macro_template),
      ),

    macro_pattern: ($) => seq('(', optional($.macro_soup), ')'),

    macro_template: ($) => seq('{', optional($.macro_soup), '}'),

    macro_soup: ($) =>
      repeat1(
        choice(
          seq('(', optional($.macro_soup), ')'),
          seq('[', optional($.macro_soup), ']'),
          seq('{', optional($.macro_soup), '}'),
          $.string,
          /[^(){}\[\]"]+/,
        ),
      ),

    // `x = e`, `x += e`, `x ??= e` — the assignment ops (`^=` parses
    // too; the real parser turns it into a teaching error for `⊕=`)
    assignment_statement: ($) =>
      seq(
        field('left', $._expression),
        field(
          'operator',
          choice(
            '=', '+=', '-=', '*=', '/=', '~/=', '%=',
            '⊕=', '⊻=', '^=', '|=', '&=', '??=',
          ),
        ),
        field('right', $._expression),
        optional(';'),
      ),

    expression_statement: ($) => seq($._expression, optional(';')),

    // ---------- patterns ----------

    pattern: ($) =>
      prec(
        -1,
        choice(
          $.identifier,
          $.wildcard_pattern,
          $.tuple_pattern,
          $.struct_pattern,
          $.tuple_variant_pattern,
          $.variant_pattern,
          $.or_pattern,
          $.literal_pattern,
          $.null_bind_pattern,
          $.atom_pattern,
        ),
      ),

    wildcard_pattern: ($) => '_',

    tuple_pattern: ($) => seq('(', commaSep1($.pattern), optional(','), ')'),

    // `Point::Origin` — a `::` chain in *pattern* position. Kept apart
    // from `path_expression` so the two can't fight over the same text.
    type_path: ($) => prec.left(sep1(choice($.identifier, $.primitive_type), '::')),

    struct_pattern: ($) =>
      seq(
        $.type_path,
        '{',
        commaSep(
          choice(
            seq(
              field('field', $.identifier),
              optional(seq(choice(':', '='), $.pattern)),
            ),
            // `T { a, .. }` — the rest
            '..',
          ),
        ),
        optional(','),
        '}',
      ),

    tuple_variant_pattern: ($) =>
      seq($.type_path, '(', commaSep1($.pattern), optional(','), ')'),

    variant_pattern: ($) => $.type_path,

    or_pattern: ($) => prec.right(seq($.pattern, $._bar, $.pattern)),

    null_bind_pattern: ($) => seq($.pattern, '?'),

    // `#EmptyList`, `#Num(n)`, `#ParseError { line }` — an atom arm
    atom_pattern: ($) =>
      prec.right(seq(
        $.atom,
        optional(choice(
          seq('(', commaSep1($.pattern), optional(','), ')'),
          seq(
            '{',
            commaSep(choice(
              seq(field('field', $.identifier), optional(seq(choice(':', '='), $.pattern))),
              '..',
            )),
            optional(','),
            '}',
          ),
        )),
      )),

    literal_pattern: ($) =>
      choice(
        $.integer,
        $.float,
        $.quantity,
        $.string,
        'true',
        'false',
        'null',
        seq('-', choice($.integer, $.float)),
      ),

    // ---------- types ----------

    _type: ($) =>
      choice(
        $.primitive_type,
        $.type_identifier,
        $.path_type,
        $.applied_type,
        $.tuple_type,
        $.array_type,
        $.dict_type,
        $.function_type,
        $.option_type,
        $.result_type,
        $.bounds_type,
        $.quantity_type,
        $.unit_type,
      ),

    primitive_type: ($) => choice('int', 'float', 'str', 'bool'),

    unit_type: ($) => seq('(', ')'),

    type_identifier: ($) => $.identifier,

    path_type: ($) => prec(1, sep1($.identifier, '::')),

    applied_type: ($) =>
      seq(
        choice($.type_identifier, $.path_type),
        '<',
        commaSep1(choice($._type, seq(".", $.identifier), seq("(", commaSep1(seq(".", $.identifier)), ")"))),
        '>',
      ),

    tuple_type: ($) => seq('(', commaSep1($._type), optional(','), ')'),

    array_type: ($) =>
      seq('[', $._type, optional(seq(';', commaSep1($.integer))), ']'),

    dict_type: ($) => seq('{', $._type, '}'),

    function_type: ($) =>
      seq('(', commaSep($._type), ')', '->', $._type),

    option_type: ($) => prec(1, seq($._type, '?')),

    result_type: ($) => prec(1, seq($._type, '!')),

    bounds_type: ($) => prec.right(-1, sep1($.identifier, '+')),

    // `m/s`, `kg*m/s^2`, `m^2`, `@unit`, `↔`, `↕`. (`px↔` is one
    // identifier, not this rule — ↕/↔ are name characters.)
    quantity_type: ($) =>
      prec(
        2,
        choice(
          seq(
            choice($.identifier, $.axis_marker),
            repeat1(
              seq(
                choice('*', '/'),
                choice($.identifier, $.axis_marker, seq('^', optional('-'), choice($.identifier, $.integer))),
              ),
            ),
          ),
          seq(
            choice($.identifier, $.axis_marker),
            repeat1(seq('^', optional('-'), choice($.identifier, $.integer))),
          ),
          seq('@', $.identifier),
          $.axis_marker,
        ),
      ),

    axis_marker: ($) => choice('↔', '↕'),

    // ---------- expressions ----------

    _expression: ($) => $.expression,

    expression: ($) =>
      choice(
        $.binary_expression,
        $.unary_expression,
        $.reduce_expression,
        $.coalesce_expression,
        $.absolve_expression,
        $.pipe_expression,
        $.if_expression,
        $.match_expression,
        $.for_expression,
        $.while_expression,
        $.loop_expression,
        $.return_expression,
        $.break_expression,
        $.continue_expression,
        $.raise_expression,
        $.collect_expression,
        $.closure,
        $.with_expression,
        $.splice_expression,
        $.range_expression,
        $.postfix_expression,
        $.for_fields_expression,
        $.call_expression,
        $.index_expression,
        $.field_expression,
        $.path_expression,
        $.table_literal,
        $.query_literal,
        $.datalog_literal,
        $.data_source,
        $.atom_expression,
        $.struct_literal,
        $.record_literal,
        $.block,
        $.array_literal,
        $.tuple_literal,
        $.parenthesized_expression,
        $.identifier,
        $.contextual_identifier,
        $.self_expression,
        $.literal,
      ),

    literal: ($) =>
      choice(
        $.integer,
        $.float,
        $.quantity,
        $.exact_literal,
        $.hex_literal,
        $.string,
        $.fstring,
        $.tstring,
        $.tagged_literal,
        'true',
        'false',
        'null',
        '()',
      ),

    // `f x` juxtaposition folds into a call; `f (x)` prefers the
    // parenthesized arg over the bare grouping.
    for_fields_expression: ($) => prec(20, seq(
      'for_fields', $._bang,
      token.immediate('('), optional($.macro_soup), ')',
    )),

    call_expression: ($) =>
      prec.left(
        10,
        seq(
          field('function', $._expression),
          field('arguments', $.arguments),
        ),
      ),

    arguments: ($) =>
      // calls are glued — `f(x)`, never `f (x)` — and args split on
      // whitespace too: `music::synth(2.0 1.0 0.001s 0.16s)`
      seq(
        token.immediate('('),
        optional(seq($.argument, repeat(seq(optional(','), $.argument)))),
        optional(','),
        ')',
      ),

    argument: ($) =>
      choice(
        seq(field('name', $.identifier), '=', field('value', $._expression)),
        // `sig!(nand => op_of)` — macro-style paren calls carry
        // pattern-arrow args the call grammar can still hold
        seq(
          field('name', choice($.identifier, $.contextual_identifier)),
          '=>',
          field('value', $._expression),
        ),
        field('value', $._expression),
      ),

    index_expression: ($) =>
      prec.left(
        10,
        seq(
          field('object', $._expression),
          // subscripts are glued — `a[i]`, never `a [i]`
          choice(token.immediate('['), token.immediate('?[')),
          field('index', commaSep1($._expression)),
          ']',
        ),
      ),

    field_expression: ($) =>
      prec.left(
        10,
        seq(
          field('object', $._expression),
          choice('.', '?.'),
          field('field', choice($.identifier, $.contextual_identifier, $.integer)),
        ),
      ),

    path_expression: ($) =>
      prec.left(
        10,
        seq(
          field('object', choice($._expression, $.primitive_type)),
          '::',
          field('field', $.identifier),
        ),
      ),

    // postfix `!` unwrap, `?` propagate, `%` percent — all glued
    postfix_expression: ($) =>
      prec.left(
        11,
        seq(
          field('value', $._expression),
          field(
            'operator',
            choice(
              // prec keeps `x!` on the glued postfix path — a plain
              // `!` also lexes there as the start of a unary `!e`
              // statement, and the immediate must win
              $._bang,
              token.immediate('?'),
              token.immediate('%'),
              token.immediate('?!'),
            ),
          ),
        ),
      ),

    unary_expression: ($) =>
      prec.right(8, seq(choice('-', '+', '~', '!', 'not'), $._expression)),

    // `∑→ m` — reduction glyph, optional axis, operand
    reduce_expression: ($) =>
      prec.right(
        8,
        seq(
          field('operator', choice('∑', '∏', '⨅', '⨆')),
          optional(choice('→', '↓')),
          $._expression,
        ),
      ),

    // a direction glyph in front of a quantity: `up 50.0px`, `→ v`
    direction_expression: ($) =>
      prec.right(
        8,
        seq(
          field('direction', choice('→', '←', '↑', '↓', '⊙', '⏪', '⏩')),
          optional($._expression),
        ),
      ),

    // precedence mirrors BinaryOp::of: |> 0, ||/&& 1, ==/!=/</<=/>/>=/≈ 2,
    // in/!in 3, & | ⊕ ⍲ ⍱ xor/nand/nor words 4, << >> 5, + - ± ∨ ∪ ⊖ ⊎ 6,
    // * / ~/ mod ∧ ⋅ × ∘ ⊗ ⊙ ∩ 7
    binary_expression: ($) => {
      const tiers = [
        [1, '|>'],
        [1, choice($._barbar, 'or')],
        [1, choice('&&', 'and')],
        [2, choice('==', '!=', '≠', '<', '>', '<=', '≤', '>=', '≥', '≈', '~=')],
        [3, choice('in', '!in', '∈', '∉')],
        [4, choice('&', $._bar, '⊕', '⊻', '⍲', '⍱', 'xor', 'nand', 'nor')],
        [5, choice('<<', '>>')],
        [6, choice('+', '-', '±', '∨', '∪', '⊖', '⊎')],
        [7, choice('*', '/', '~/', 'mod', '∧', '⋅', '·', '×', '∘', '⊗', '⊙', '∩')],
      ];
      return choice(
        ...tiers.map(([power, op]) =>
          prec.left(
            power,
            seq(
              field('left', $._expression),
              field('operator', op),
              field('right', $._expression),
            ),
          ),
        ),
      );
    },

    coalesce_expression: ($) =>
      prec.right(0, seq(field('value', $._expression), '??', field('fallback', $._expression))),

    absolve_expression: ($) =>
      prec.right(0, seq(field('value', $._expression), 'absolve', field('handler', $._expression))),

    pipe_expression: ($) =>
      prec.left(0, seq(field('value', $._expression), '|>', field('function', $._expression))),

    range_expression: ($) =>
      prec.left(
        3,
        seq(
          field('start', $._expression),
          field('operator', choice('..', '..=')),
          field('end', $._expression),
        ),
      ),

    if_expression: ($) =>
      prec.right(
        seq(
          'if',
          field('condition', choice($._expression, $.let_condition)),
          field('consequence', $.block),
          optional(seq('else', field('alternative', choice($.block, $.if_expression)))),
        ),
      ),

    let_condition: ($) =>
      seq('let', field('pattern', $.pattern), '=', field('value', $._expression)),

    match_expression: ($) =>
      seq(
        'match',
        field('value', $._expression),
        '{',
        repeat(choice($.match_arm, $.panic_terminator)),
        '}',
      ),

    match_arm: ($) =>
      seq(
        field('pattern', $.pattern),
        optional(seq('if', field('guard', $._expression))),
        '=>',
        field('body', $._expression),
        optional(','),
      ),

    panic_terminator: ($) => seq('!', optional(',')),

    for_expression: ($) =>
      seq(
        'for',
        field('pattern', $.pattern),
        'in',
        field('iterator', $._expression),
        // `for x in xs { }`, `for x in xs collect e`,
        // `for x in xs if p(x) collect e`
        field(
          'body',
          choice($.block, seq(optional($.if_clause), $.collect_expression)),
        ),
      ),

    while_expression: ($) =>
      seq(
        'while',
        field('condition', choice($._expression, $.let_condition)),
        field('body', $.block),
      ),

    loop_expression: ($) => seq('loop', field('body', $.block)),

    return_expression: ($) => prec.right(seq('return', optional($._expression))),
    break_expression: ($) => prec.right(seq('break', optional($._expression))),
    continue_expression: ($) => 'continue',
    raise_expression: ($) => prec.right(seq('raise', $._expression)),
    collect_expression: ($) => prec.right(seq('collect', $._expression)),

    closure: ($) =>
      prec.dynamic(
        5,
        prec.right(
          seq(
            choice(
              // `|x: T| -> R body`
              seq(
                '|',
                commaSep($.binding),
                // a spaced `|` lexes as the infix `_bar` token; a
                // param list can still end on it (`|x| {…}`)
                choice('|', $._bar),
              ),
              // `|| body` — no params
              '||',
            ),
            optional(seq('->', field('return_type', $._type))),
            field('body', $._expression),
          ),
        ),
      ),

    with_expression: ($) =>
      seq(
        'with',
        field('name', $.identifier),
        '=',
        field('spec', $._expression),
        field('body', $.block),
      ),

    // `$expr` — a query{} splice
    splice_expression: ($) => prec.right(9, seq('$', $._expression)),

    // `table { … }` / `query { … }` / `datalog { … }` — the datalog
    // sub-language reads braces-balanced soup here; search needs the
    // boundary, not the rows.
    // `zset { … }` is a table body lifted to a Z-set (`w` the counts)
    table_literal: ($) => seq(choice('table', 'zset'), $.macro_template),
    query_literal: ($) => seq('query', $.macro_template),
    datalog_literal: ($) => seq('datalog', $.macro_template),

    // `data "name-or-url"`
    data_source: ($) => seq('data', field('source', $.string)),

    struct_literal: ($) =>
      seq(
        field('name', choice($.identifier, $.path_expression)),
        '{',
        commaSep(
          choice(
            $.struct_field,
            seq('..', field('base', $._expression)),
          ),
        ),
        optional(','),
        '}',
      ),

    struct_field: ($) =>
      seq(
        field('name', $.identifier),
        optional(seq(choice('=', ':'), field('value', $._expression))),
      ),

    record_literal: ($) =>
      seq(
        '{',
        optional(seq($.record_field, repeat(seq(optional(','), $.record_field)))),
        optional(','),
        '}',
      ),

    record_field: ($) =>
      seq(
        field('name', choice($.identifier, $.string)),
        optional(seq(choice(':', '='), field('value', $._expression))),
      ),

    block: ($) =>
      seq(
        '{',
        repeat($._statement),
        // a trailing bare expression is the block's yield, not a stmt
        optional(field('yield', prec(2, $._expression))),
        '}',
      ),

    array_literal: ($) =>
      seq(
        '[',
        optional(
          seq(
            // `[a b]` — whitespace separates just like a comma, so
            // `[a[x-1] for …]` reads `a`, `[x-1]` as two elements and
            // the clauses still attach at the tail
            $._expression,
            repeat(seq(optional(','), $._expression)),
            // `[e for x in xs if p]` — comprehension clauses
            repeat(choice($.for_clause, $.if_clause)),
          ),
        ),
        optional(','),
        ']',
      ),

    for_clause: ($) => seq('for', field('pattern', $.pattern), 'in', field('iterator', $._expression)),
    if_clause: ($) => seq('if', field('condition', $._expression)),

    tuple_literal: ($) =>
      seq('(', $._expression, ',', commaSep($._expression), optional(','), ')'),

    parenthesized_expression: ($) => seq('(', $._expression, ')'),

    self_expression: ($) => 'self',


    identifier: ($) =>
      new RegExp(
        `${IDENT_START.source}(${IDENT_CONT.source})*(\\^${IDENT_CONT.source}+)*`,
        'u',
      ),

    // contextual words — operators and decl heads that also appear
    // as plain values: `map1(a, not)`, `data("x")!`, `unit()`,
    // `table(x, y)`
    contextual_identifier: ($) =>
      choice(
        'not', 'and', 'or', 'mod', 'xor', 'nand', 'nor', 'collect',
        'data', 'table', 'zset', 'query', 'datalog', 'with',
        'unit', 'axis', 'needs', 'opp', 'space', 'notation', 'subscript', 'for_fields',
      ),

    integer: ($) => /#?\d[\d_]*/,

    // `1.5`, `1e9`, `1.0e-4` — exponent form counts as float too
    float: ($) => /#?\d[\d_]*(\.\d+)?[eE][+-]?\d+|#?\d[\d_]*\.\d+/,

    // `25kW`, `3.0px`, `18tile`, `1.0px↔` — a number with its unit
    // glued on; axes ride inside the unit like in `px↔`
    quantity: ($) => /#?\d[\d_]*(\.\d+)?([eE][+-]?\d+)?[\p{L}_←-⇿⌀-⍏⎀-⏿■-◿☀-➿⟰-⟿⤀-⥿⬀-⯿]+(\^[+-]?\d+)?/u,

    // `#EmptyList` — an atom: a `#` glued to a name, no declaration
    atom: ($) =>
      token(seq('#', new RegExp(`${IDENT_START.source}(${IDENT_CONT.source})*`, 'u'))),

    // `#EmptyList`, `#ParseError(line: 3)`, `#EmptyList("the list was empty")`
    // — the payload's `(` is glued to the name
    atom_expression: ($) =>
      prec.right(20, seq(
        $.atom,
        optional(seq(
          token.immediate('('),
          optional(seq($.atom_argument, repeat(seq(',', $.atom_argument)), optional(','))),
          ')',
        )),
      )),

    atom_argument: ($) =>
      choice(
        seq(field('name', $.identifier), ':', field('value', $._expression)),
        $._expression,
      ),

    // `#1.10` — exact decimal
    exact_literal: ($) => token(seq('#', /#?\d[\d_]*(\.\d+)?/)),

    hex_literal: ($) => /0x[0-9a-fA-F_]+/,

    // "…", r"…", r#"…", r##"…", and the """…""" docstring. Plain
    // strings may run over lines (`const START = "…\n…"` in the
    // evalworld pages).
    string: ($) =>
      // one token each — `//` inside the quotes must not lex as a
      // comment extra
      choice(
        token(seq('"""', /([^"]|"[^"]|""[^"])*/, '"""')),
        token(seq(optional(/r#*/), '"', /([^"\\]|\\.)*/, '"')),
      ),

    // f"…{expr}…" — interpolations are real nodes
    fstring: ($) =>
      seq(
        'f"',
        repeat(choice(token.immediate(prec(1, /([^"{\\]|\\.)+/)), token.immediate('{{'), token.immediate('}}'), $.interpolation)),
        token.immediate('"'),
      ),

    // t"…{expr}…" — PEP 750-style template literal with real interpolation nodes
    tstring: ($) =>
      seq(
        't"',
        repeat(choice(token.immediate(prec(1, /([^"{\\]|\\.)+/)), token.immediate('{{'), token.immediate('}}'), $.interpolation)),
        token.immediate('"'),
      ),

    interpolation: ($) => seq('{', $._expression, '}'),

    // `name"…"` — a tag glued to a string. Single-letter tags `f`, `r`,
    // and `t` are claimed by `f"…"` interpolation, `r"…"` raw strings,
    // and `t"…"` templates.
    tagged_literal: ($) =>
      token(
        choice(
          /[a-eg-qs-su-zA-Z_][a-zA-Z0-9_]*"([^"\\]|\\.)*"/,
          /[a-zA-Z_][a-zA-Z0-9_]+"([^"\\]|\\.)*"/,
        ),
      ),
  },
});

function sep1(rule, separator) {
  return seq(rule, repeat(seq(separator, rule)));
}

function commaSep(rule) {
  return optional(commaSep1(rule));
}

function commaSep1(rule) {
  return seq(rule, repeat(seq(',', rule)));
}
