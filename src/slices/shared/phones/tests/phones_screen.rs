//! A person's screen and an agent on one phone: the person may open it while the agent holds it, and neither is
//! refused. The stand-ins are the test's.
use super::phones_line::*;
use super::phones_rig::*;

#[tokio::test]
async fn a_persons_screen_and_the_agents_holding_refuse_each_other_nothing() {
    let l = line();
    let bridge = l.rig.bridge_on(&l.lending);
    let usb = listed(&bridge, "Usb One").await;
    let screen = bridge.open("a", &usb, false).await.unwrap().session;
    l.take("a1").unwrap();
    bridge.frame("a", &screen).await.unwrap();
    bridge.stop("a", &screen).unwrap();
    bridge.open("a", &usb, false).await.unwrap();
    assert!(l.lending.has(&l.phone, "a1"));
}
