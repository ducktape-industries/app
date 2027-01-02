use super::*;
use futures::FutureExt as _;

#[test]
fn the_slot_goes_to_a_needed_compile_before_earlier_speculative_work() {
    let queue = Arc::new(Queue::default());
    let active = Arc::new(Job::default());
    let ahead = Arc::new(Job::default());
    let opened = Arc::new(Job::default());
    let turn = queue.turn(&active).now_or_never().expect("idle");
    let mut work_ahead = std::pin::pin!(queue.turn(&ahead));
    assert!(work_ahead.as_mut().now_or_never().is_none());
    assert!(!queue.should_yield(&active));
    let _opened = Claim::new(queue.clone(), opened.clone(), true);
    let mut needed = std::pin::pin!(queue.turn(&opened));
    assert!(needed.as_mut().now_or_never().is_none());
    assert!(queue.should_yield(&active));
    drop(turn);
    assert!(work_ahead.as_mut().now_or_never().is_none());
    let turn = needed.as_mut().now_or_never().expect("pane first");
    assert!(work_ahead.as_mut().now_or_never().is_none());
    drop(turn);
    assert!(work_ahead.as_mut().now_or_never().is_some());
}

#[test]
fn an_opened_pane_can_claim_code_already_in_the_slot() {
    let queue = Arc::new(Queue::default());
    let active = Arc::new(Job::default());
    let other = Arc::new(Job::default());
    let _turn = queue.turn(&active).now_or_never().expect("idle");
    let mut pane = Claim::new(queue.clone(), active.clone(), false);
    let _other = Claim::new(queue.clone(), other.clone(), true);
    let mut waiting = Box::pin(queue.turn(&other));
    assert!(waiting.as_mut().now_or_never().is_none());
    assert!(queue.should_yield(&active));
    pane.set(true);
    assert!(!queue.should_yield(&active));
    let another_pane = Claim::new(queue.clone(), active.clone(), true);
    drop(pane);
    assert!(!queue.should_yield(&active));
    drop(another_pane);
    assert!(queue.should_yield(&active));
    drop(waiting);
    assert!(!queue.should_yield(&active));
}
