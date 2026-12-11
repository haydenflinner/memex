use spline::{solve, solve_with_ends, EndControls, Pt};

fn dump(tag: &str, knots: &[Pt], closed: bool) {
    let cubics = solve(knots, closed).unwrap_or_default();
    let count = cubics.len();
    let point_count = 1 + 3 * count;
    println!("{} {} {}", tag, count, point_count);
    // Start point is knots[0].
    println!("{:.17} {:.17}", knots[0].x, knots[0].y);
    for c in &cubics {
        for p in [c.p1, c.p2, c.p3] {
            println!("{:.17} {:.17}", p.x, p.y);
        }
    }
}

fn main() {
    dump(
        "OPEN",
        &[
            Pt::new(0.0, 0.0),
            Pt::new(30.0, 60.0),
            Pt::new(80.0, 20.0),
            Pt::new(130.0, 90.0),
            Pt::new(180.0, 10.0),
        ],
        false,
    );
    dump(
        "CLOSED",
        &[
            Pt::new(0.0, 0.0),
            Pt::new(40.0, -30.0),
            Pt::new(100.0, 10.0),
            Pt::new(60.0, 80.0),
            Pt::new(10.0, 50.0),
        ],
        true,
    );
    dump(
        "SHARP",
        &[
            Pt::new(0.0, 0.0),
            Pt::new(10.0, 0.0),
            Pt::new(10.0, 10.0),
            Pt::new(20.0, 10.0),
            Pt::new(20.0, 0.0),
            Pt::new(30.0, 0.0),
            Pt::new(30.0, -20.0),
        ],
        false,
    );
    {
        let knots = [Pt::new(0.0, 0.0), Pt::new(50.0, 50.0), Pt::new(100.0, 0.0)];
        let controls = EndControls {
            start: Some(Pt::new(-30.0, 10.0)),
            end: Some(Pt::new(140.0, 40.0)),
        };
        let cubics = solve_with_ends(&knots, &controls).unwrap_or_default();
        let count = cubics.len();
        println!("ENDS {} {}", count, 1 + 3 * count);
        println!("{:.17} {:.17}", knots[0].x, knots[0].y);
        for c in &cubics {
            for p in [c.p1, c.p2, c.p3] {
                println!("{:.17} {:.17}", p.x, p.y);
            }
        }
    }
    dump("TWO", &[Pt::new(0.0, 0.0), Pt::new(100.0, 0.0)], false);
}
