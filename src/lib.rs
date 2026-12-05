use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;

pub const BASE_URL: &str = "https://api.infrai.cc/v1";

#[derive(Debug, Clone, PartialEq)]
pub struct CourseDelivery {
    pub course_id: String,
    pub learner: String,
    pub deadline_days: u32,
    pub lessons_due: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DeliveryDecision {
    Continue,
    RechargeThenContinue,
}

pub fn decide_delivery(balance_usd: f64, recharge_trigger_usd: f64) -> DeliveryDecision {
    if balance_usd <= recharge_trigger_usd {
        DeliveryDecision::RechargeThenContinue
    } else {
        DeliveryDecision::Continue
    }
}

#[derive(Debug)]
pub enum InfraiError {
    MissingKey,
    Transport(String),
    Api { status: u16, message: String },
    Decode(String),
    Signature,
}

impl std::fmt::Display for InfraiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingKey => write!(f, "INFRAI_API_KEY is required"),
            Self::Transport(value) => write!(f, "transport error: {value}"),
            Self::Api { status, message } => {
                write!(f, "Infrai request rejected ({status}): {message}")
            }
            Self::Decode(value) => write!(f, "invalid Infrai envelope: {value}"),
            Self::Signature => write!(f, "notification signature did not verify"),
        }
    }
}

impl std::error::Error for InfraiError {}

#[derive(Debug, Deserialize)]
struct Envelope<T> {
    ok: bool,
    data: Option<T>,
    error: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
struct BalanceData {
    balance_usd: f64,
}

#[derive(Debug, Deserialize)]
struct MessageData {
    message_id: String,
}

pub struct InfraiClient {
    http: reqwest::Client,
    key: String,
    pub base_url: &'static str,
}

impl InfraiClient {
    pub fn from_env() -> Result<Self, InfraiError> {
        let key = std::env::var("INFRAI_API_KEY").map_err(|_| InfraiError::MissingKey)?;
        Ok(Self {
            http: reqwest::Client::new(),
            key,
            base_url: BASE_URL,
        })
    }

    async fn request<T: for<'de> Deserialize<'de>>(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<T, InfraiError> {
        let mut delay_ms = 250u64;
        for attempt in 0..4 {
            let mut request = self
                .http
                .request(method.clone(), format!("{}{}", self.base_url, path))
                .header("Authorization", format!("Bearer {}", self.key));
            if let Some(value) = &body {
                request = request.json(value);
            }
            let response = request
                .send()
                .await
                .map_err(|e| InfraiError::Transport(e.to_string()))?;
            let status = response.status().as_u16();
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok());
            let raw = response
                .text()
                .await
                .map_err(|e| InfraiError::Transport(e.to_string()))?;
            let envelope: Envelope<T> =
                serde_json::from_str(&raw).map_err(|e| InfraiError::Decode(e.to_string()))?;
            if envelope.ok {
                return envelope
                    .data
                    .ok_or_else(|| InfraiError::Decode("successful response has no data".into()));
            }
            if status == 429 && attempt < 3 {
                tokio::time::sleep(std::time::Duration::from_millis(
                    retry_after.unwrap_or(delay_ms),
                ))
                .await;
                delay_ms *= 2;
                continue;
            }
            return Err(InfraiError::Api {
                status,
                message: envelope
                    .error
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "request rejected".into()),
            });
        }
        Err(InfraiError::Transport("retry budget exhausted".into()))
    }

    pub async fn balance(&self) -> Result<f64, InfraiError> {
        let value: BalanceData = self
            .request(reqwest::Method::GET, "/account/balance", None)
            .await?;
        Ok(value.balance_usd)
    }

    pub async fn configure_autorecharge(
        &self,
        trigger_balance: f64,
        recharge_amount: f64,
    ) -> Result<(), InfraiError> {
        let body = serde_json::json!({ "trigger_balance": trigger_balance, "recharge_amount": recharge_amount });
        let _: serde_json::Value = self
            .request(
                reqwest::Method::PUT,
                "/account/autorecharge/configure",
                Some(body),
            )
            .await?;
        Ok(())
    }

    pub async fn send_recharge_notice(
        &self,
        to: &str,
        course: &CourseDelivery,
    ) -> Result<String, InfraiError> {
        let body = serde_json::json!({
            "to": to,
            "subject": "Course delivery balance restored",
            "body": format!("Course {} has {} lessons due within {} days.", course.course_id, course.lessons_due, course.deadline_days)
        });
        let value: MessageData = self
            .request(reqwest::Method::POST, "/email/send", Some(body))
            .await?;
        Ok(value.message_id)
    }
}

pub fn verify_notification(
    secret: &[u8],
    payload: &[u8],
    signature_hex: &str,
) -> Result<(), InfraiError> {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret).map_err(|_| InfraiError::Signature)?;
    mac.update(payload);
    let expected = mac.finalize().into_bytes();
    let actual = hex_bytes(signature_hex).ok_or(InfraiError::Signature)?;
    if expected.as_slice() == actual.as_slice() {
        Ok(())
    } else {
        Err(InfraiError::Signature)
    }
}

fn hex_bytes(value: &str) -> Option<Vec<u8>> {
    if value.len() % 2 != 0 {
        return None;
    }
    (0..value.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&value[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadline_delivery_continues_after_a_low_balance_recharge() {
        let course = CourseDelivery {
            course_id: "rust-101".into(),
            learner: "learner@example.test".into(),
            deadline_days: 3,
            lessons_due: 2,
        };
        assert_eq!(course.deadline_days, 3);
        assert_eq!(
            decide_delivery(0.40, 1.00),
            DeliveryDecision::RechargeThenContinue
        );
        assert_eq!(decide_delivery(4.00, 1.00), DeliveryDecision::Continue);
    }

    #[test]
    fn notification_signature_is_verified() {
        let secret = b"course-secret";
        let payload = br#"{"event":"autorecharge.charged"}"#;
        let mut mac = Hmac::<Sha256>::new_from_slice(secret).unwrap();
        mac.update(payload);
        let signature = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        assert!(verify_notification(secret, payload, &signature).is_ok());
    }
}
