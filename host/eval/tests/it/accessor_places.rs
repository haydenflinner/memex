use literate_eval::run_source;

// r[verify lina.sub.remove]
// r[verify lina.place.let]
#[test]
fn mutable_places_run_in_page_checks() {
    let report = run_source(r#"
struct Grid { cells: [int], gone: [bool] }
impl Grid {
    subscript(x: int, y: int) -> int {
        inout { yield self.cells[y * 2 + x]; }
        remove { self.gone[y * 2 + x] = true; }
    }
}
let grid = Grid { cells = [0, 0, 0, 0], gone = [false, false, false, false] };
grid[1, 0] = 7;
let slot = &grid[1, 0];
slot += 3;
slot.remove();
check grid.cells[1] == 10
check slot == 10
check grid.gone[1]
"#);
    assert!(report.top_level_error.is_none(), "{report:?}");
    assert!(report.ok(), "{report:?}");
    assert_eq!(report.check_count(), 3);
}

#[test]
fn accessor_effects_do_not_bypass_page_authority() {
    let report = run_source(r#"
needs {};
use game;
struct Grid { cells: [int] }
impl Grid {
    subscript(i: int) -> int {
        get { game::score("places", 1.0); self.cells[i] }
    }
}
let grid = Grid { cells = [1] };
let value = grid[0];
"#);
    assert!(report.has_compile_error(), "{report:?}");
}

#[test]
fn accessor_finalizers_run_inside_page_checks() {
    let report = run_source(r#"
struct Grid { cells: [int], log: [int] }
impl Grid {
    subscript(i: int) -> int {
        inout { yield self.cells[i]; self.log.push(self.cells[i]); }
    }
}
let grid = Grid { cells = [1], log = [] };
fn touch() { let p = &grid[0]; p += 2; }
touch();
check grid.log == [3]
"#);
    assert!(report.ok(), "{report:?}");
}

#[test]
fn finalizers_do_not_bypass_page_authority() {
    let report = run_source(r#"
needs {};
use game;
struct Grid { cells: [int] }
impl Grid {
    subscript(i: int) -> int {
        inout { yield self.cells[i]; game::score("places", 1.0); }
    }
}
let grid = Grid { cells = [1] };
grid[0] = 3;
"#);
    assert!(report.has_compile_error(), "{report:?}");
}
