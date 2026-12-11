#!/usr/bin/env nu
# Compile-time FizzBuzz and Fibonacci — the naive versions.
#
# Requires the `const-fn` branch of this nushell fork:
#   https://github.com/haydenflinner/nushell/tree/const-fn
#
# On that branch `const` can call user `def`s and closures, so the parser
# runs ordinary code. Nothing below is unrolled: `fib` recurses and `each`
# iterates, and both consts exist before the program's first line runs.

def fib [n] {
    if $n < 2 { $n } else { (fib ($n - 1)) + (fib ($n - 2)) }
}
const f10 = fib 10

def fb [n] {
    if ($n mod 15) == 0 { "fizzbuzz" } else if ($n mod 3) == 0 { "fizz" } else if ($n mod 5) == 0 { "buzz" } else { $n }
}
const fizzbuzz = (1..15 | each {|n| fb $n } | str join " ")

print $"fib\(10\) = ($f10)"
print $"fizzbuzz = ($fizzbuzz)"

# Uncomment to watch the *parser* reject the file — division happens at
# parse time, so this is a compile error, not a runtime one.
# const impossible = 1 / 0
