# stage 3 of 3 — the window: a text browser
# view.nu — a minimal text browser. Just enough to read a markdown file.
#
# Keys: j/down k/up g/G home/end q/ctrl-c quit.

def render [lines: list<string>, top: int, height: int] {
    print -n "\u{1b}[H"   # cursor home
    mut in_code = false
    let visible = ($lines | skip $top | first $height)
    for line in $visible {
        mut out = $line
        mut style = ""
        if ($line =~ '^```') {
            $in_code = (not $in_code)
            $out = "┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈┈"
            $style = "\u{1b}[2m"
        } else if $in_code {
            $style = "\u{1b}[36m"        # cyan for code
        } else if ($line =~ '^# ') {
            $out = ($line | str replace -r '^# ' '')
            $style = "\u{1b}[1;7m"       # bold reverse for h1
        } else if ($line =~ '^##') {
            $out = ($line | str replace -r '^#+ ' '')
            $style = "\u{1b}[1m"         # bold for headers
        } else if ($line =~ '^\s*[-*] ') {
            $out = ($line | str replace -r '[-*] ' '• ')
        }
        print -n $"($style)($out)\u{1b}[0m\u{1b}[K\r\n"
    }
    # status line
    print -n $"\u{1b}[7m── ($top)..($top + $height) / ($lines | length) ── q quits ──\u{1b}[0m\u{1b}[K"
}

def main [file: path = "pandora.md"] {
    let lines = (open $file | lines)
    let sz = (term size)
    let height = ([($sz.rows - 2), 5] | math max)

    # enter alternate screen, hide cursor
    print -n "\u{1b}[?1049h\u{1b}[?25l"
    mut top = 0
    render $lines $top $height
    loop {
        let ev = (input listen --types [key])
        let max_top = ([(($lines | length) - $height), 0] | math max)
        $top = (match [$ev.key_type $ev.code] {
            ["char" "q"] | ["char" "esc"] => { break }
            ["char" "j"] | ["other" "down"]  => { [($top + 1), $max_top] | math min }
            ["char" "k"] | ["other" "up"]    => { [($top - 1), 0] | math max }
            ["other" "pagedown"] | ["char" " "] => { [($top + $height), $max_top] | math min }
            ["other" "pageup"]   => { [($top - $height), 0] | math max }
            ["char" "g"] => { 0 }
            ["char" "G"] => { $max_top }
            _ => { $top }
        })
        render $lines $top $height
    }
    print -n "\u{1b}[?25h\u{1b}[?1049l"   # restore cursor + main screen
}
