//! A device that re-dials has two conns for a moment, and the keeper
//! runs each conn on its own tasks. The world's entry for the device
//! belongs to the newest conn, whatever order the two conns register
//! and tear down in (chaos run 23, devlog-durability-2026-12-09).

use super::*;

/// The deny every frame of a device without a world entry gets.
fn ghosted(outs: &[Out]) -> bool {
    outs.iter()
        .any(|o| matches!(&o.frame, Frame::Deny { hint: Some(h), .. } if h == "not connected"))
}

/// An idle frame: an empty `unwatch` answers nothing on a live link.
fn idle() -> Frame {
    Frame::Unwatch { ids: vec![] }
}

/// The interleaving of the keeper trace: conn 5 registers and says `hi`,
/// and only then does displaced conn 3 finish its teardown. Before the
/// fix the keeper's teardown called the generation-less `on_leave` here,
/// which dropped conn 5's entry; every frame the device sent after that
/// was denied "not connected" while its link stayed up.
// r[verify keeper.link.generation]
#[test]
fn a_displaced_conns_late_leave_keeps_the_live_entry() {
    let (_t, mut w) = host();
    let dev = IdentityKey::generate().device_id();
    assert!(w.on_link_hi(&dev, who("bob"), 3).is_some());
    assert!(w.on_link_hi(&dev, who("bob"), 5).is_some());
    let outs = w.on_link_leave(&dev, 3);
    assert!(outs.is_empty());
    assert!(w.peers.contains_key(&dev), "conn 3's leave removed conn 5's entry");
    assert!(!ghosted(&w.on_frame(&dev, idle())), "conn 5's frames are denied");
    // The live conn's own leave still ends the entry.
    w.on_link_leave(&dev, 5);
    assert!(!w.peers.contains_key(&dev));
    assert!(ghosted(&w.on_frame(&dev, idle())));
}

/// The other order of a registration race: the newer conn said `hi`
/// first. The older conn's late `hi` changes nothing and is refused, so
/// the keeper closes that conn.
// r[verify keeper.link.generation]
#[test]
fn an_older_conns_late_hi_is_refused() {
    let (_t, mut w) = host();
    let dev = IdentityKey::generate().device_id();
    assert!(w.on_link_hi(&dev, who("bob"), 7).is_some());
    assert!(w.on_link_hi(&dev, who("mallory"), 6).is_none());
    assert_eq!(w.peers[&dev].link, 7);
    assert_eq!(w.peers[&dev].who.name, "bob");
    // Conn 6 tears down: conn 7's entry stays.
    w.on_link_leave(&dev, 6);
    assert!(w.peers.contains_key(&dev));
}

/// A conn that re-says `hi` on its own link keeps its entry and opens a
/// new session, as `on_hi` always did.
// r[verify keeper.link.generation]
#[test]
fn a_re_hi_on_the_same_conn_keeps_the_entry() {
    let (_t, mut w) = host();
    let dev = IdentityKey::generate().device_id();
    assert!(w.on_link_hi(&dev, who("bob"), 4).is_some());
    assert!(w.on_link_hi(&dev, who("bob"), 4).is_some());
    assert_eq!(w.peers[&dev].link, 4);
    w.on_link_leave(&dev, 4);
    assert!(!w.peers.contains_key(&dev));
}
