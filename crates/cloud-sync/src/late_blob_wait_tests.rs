use super::*;

#[test]
fn waits_for_both_bounds_and_resets_on_revision_change() {
    let rev = Rev("generation1".into());
    let observe = |state, now| decide(state, &rev, now, LateBlobPolicy::FOLDER_CLIENT);
    let (decision, first) = observe(None, 100);
    assert_eq!(decision, Decision::Wait);
    assert_eq!(first.attempts, 1);
    let (decision, second) = observe(Some(first), 105);
    assert_eq!(decision, Decision::Wait);
    let (decision, third) = observe(Some(second), 699);
    assert_eq!(decision, Decision::Wait);
    let (decision, late) = observe(Some(third), 700);
    assert_eq!(decision, Decision::Escalate);
    let (decision, new) = decide(
        Some(late),
        &Rev("generation2".into()),
        701,
        LateBlobPolicy::FOLDER_CLIENT,
    );
    assert_eq!(decision, Decision::Wait);
    assert_eq!((new.attempts, new.first_seen), (1, 701));
    let (_, first) = observe(None, 100);
    let (decision, second) = observe(Some(first), 700);
    assert_eq!(decision, Decision::Wait);
    assert_eq!(observe(Some(second), 700).0, Decision::Escalate);
}
