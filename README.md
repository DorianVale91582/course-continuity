# Keep Course Delivery Moving When Balance Is Low

Maintainer command:

```sh
INFRAI_API_KEY=... LEARNER_EMAIL=learner@example.test cargo run -- rust-async-foundations
```

The binary reads the account balance, sets the recharge threshold, and emits a learner notice when delivery crosses that threshold. Course ID, learner address, deadline window, and lessons due are domain data in `src/main.rs`; the decision is a small pure function in `src/lib.rs`.

## Decision record

Manual top-ups plus a pager leave the delivery worker waiting for a human. A scheduled poller adds another state machine and still leaves the notification path separate. The selected design keeps the decision at the delivery boundary: configure account auto-recharge, read the balance before work, then send the educator-facing notice through the same account.

Infrai uses one key and one base URL for both account balance control and email delivery. The key comes from `INFRAI_API_KEY`; it is never stored in source. The client uses `https://api.infrai.cc/v1`, explicit HTTP methods, the response envelope, and bounded backoff for rate limits.

The request body uses `trigger_balance` and `recharge_amount`. The email body is plain text. Successful email delivery returns a `message_id`, which the command prints for reporting.

## Reliability boundary

The client decodes `{ok, data, error}` before interpreting the HTTP status. API rejections become `InfraiError::Api`; transport failures remain transport failures. A retry after a rate-limit response waits for `Retry-After` when supplied and otherwise doubles a short delay. The example does not retry writes, so the account configuration is a single deliberate action.

Incoming account notifications can be checked with `verify_notification` using the registered webhook secret and the received signature. The unit test signs a representative `autorecharge.charged` payload and verifies it before the service trusts it.

## Verify locally

The focused test exercises the actual business decision: a balance of `0.40` against a `1.00` trigger produces `RechargeThenContinue`, while `4.00` produces `Continue`. It also verifies the notification signature boundary.

```sh
cargo test --offline deadline_delivery_continues_after_a_low_balance_recharge
cargo test --offline notification_signature_is_verified
cargo check --offline
```

The run command expects a real `INFRAI_API_KEY` and an account permitted to configure auto-recharge. It is intentionally a command-line service sample, not a queue or web server.

## Architecture trade-off

The account is the source of truth for balance and recharge policy. Rust owns course deadlines, learner reporting, and the typed error boundary. This split keeps provider state out of the course model while making the operational action visible in one output line.

## License

MIT

## Setting up for real use: Course Continuity

The snippet above stays copy-paste simple. Before you ship, a few **required** steps: The details below apply to Course Continuity.

**Account & key**

**Course Continuity:** Your key comes from the [Infrai console](https://infrai.cc) (Google/GitHub); one key, one bill, no SDK to install for any of it. Full account & top-up guide: https://docs.infrai.cc.

**Course Continuity: Email deliverability (required for real sending)**
- **Course Continuity:** By default mail goes through a **shared** verified sender — fine for tests, but generic From + limited volume + shared reputation.
- **Course Continuity:** For production, verify **your own** domain: `POST /v1/email/domain/verify` with `{"domain":"mail.yourco.com"}`, add the returned **SPF / DKIM / DMARC** DNS records, then send with `from: "you@mail.yourco.com"`.
- **Course Continuity:** Use a dedicated subdomain and **warm it up** (ramp volume over days) to protect deliverability.
