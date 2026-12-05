use course_continuity::{decide_delivery, CourseDelivery, DeliveryDecision, InfraiClient};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let course = CourseDelivery {
        course_id: std::env::args()
            .nth(1)
            .unwrap_or_else(|| "rust-async-foundations".into()),
        learner: std::env::var("LEARNER_EMAIL").unwrap_or_else(|_| "learner@example.test".into()),
        deadline_days: 7,
        lessons_due: 3,
    };
    let trigger_balance = 1.00;
    let client = InfraiClient::from_env()?;
    let balance = client.balance().await?;
    client
        .configure_autorecharge(trigger_balance, 10.00)
        .await?;
    match decide_delivery(balance, trigger_balance) {
        DeliveryDecision::RechargeThenContinue => {
            let message_id = client
                .send_recharge_notice(&course.learner, &course)
                .await?;
            println!("course={} deadline_days={} lessons_due={} balance={balance:.2} action=recharge_then_continue message_id={message_id}", course.course_id, course.deadline_days, course.lessons_due);
        }
        DeliveryDecision::Continue => println!(
            "course={} deadline_days={} lessons_due={} balance={balance:.2} action=continue",
            course.course_id, course.deadline_days, course.lessons_due
        ),
    }
    Ok(())
}
