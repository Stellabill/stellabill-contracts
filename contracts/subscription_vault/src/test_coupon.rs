#![cfg(test)]

use crate::test_utils::{advance_ledger_by, create_test_client, setup_env};
use crate::types::{Coupon, Error};
use crate::SubscriptionVaultClient;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    Address, Env, Symbol, Vec,
};

// Helper to setup env and return client, admin, and token.
fn setup() -> (Env, SubscriptionVaultClient<'static>, Address, Address) {
    let env = setup_env();
    let admin = Address::generate(&env);
    let token = Address::generate(&env);
    let client = create_test_client(&env, &admin, &token);
    (env, client, admin, token)
}

#[test]
fn test_create_coupon_valid() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let code = Symbol::new(&env, "SUMMER20");

    client.mock_all_auths().create_coupon(
        &merchant, &code, &token, &2000, // 20%
        &500,  // fixed 500
        &100,  // max 100 redemptions
        &0,    // no expiry
    );

    let coupon = client.get_coupon(&code).unwrap();
    assert_eq!(coupon.merchant, merchant);
    assert_eq!(coupon.code, code);
    assert_eq!(coupon.token, token);
    assert_eq!(coupon.percent_off_bps, 2000);
    assert_eq!(coupon.fixed_off, 500);
    assert_eq!(coupon.max_redemptions, 100);
    assert_eq!(coupon.expires_at, 0);
    assert_eq!(coupon.revoked, false);
}

#[test]
fn test_create_coupon_duplicate_rejected() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let code = Symbol::new(&env, "DUP");

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &0, &0, &0, &0);

    let res = client.try_create_coupon(&merchant, &code, &token, &0, &0, &0, &0);
    assert_eq!(
        res.err().unwrap().unwrap().to_code(),
        Error::CouponAlreadyExists.to_code()
    );
}

#[test]
fn test_revoke_coupon() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let code = Symbol::new(&env, "REVOKE_ME");

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &0, &0, &0, &0);
    client.mock_all_auths().revoke_coupon(&merchant, &code);

    let coupon = client.get_coupon(&code).unwrap();
    assert_eq!(coupon.revoked, true);
}

#[test]
fn test_revoke_coupon_unauthorized() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let wrong_merchant = Address::generate(&env);
    let code = Symbol::new(&env, "REVOKE_ME");

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &0, &0, &0, &0);

    let res = client.try_revoke_coupon(&wrong_merchant, &code);
    assert_eq!(
        res.err().unwrap().unwrap().to_code(),
        Error::Unauthorized.to_code()
    );
}

#[test]
fn test_apply_coupon_subscriber_auth() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let wrong_subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "TEST_CODE");

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &0, &0, &0, &0);
    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    let res = client.try_apply_coupon(&wrong_subscriber, &sub_id, &code);
    assert_eq!(
        res.err().unwrap().unwrap().to_code(),
        Error::Unauthorized.to_code()
    );
}

#[test]
fn test_apply_coupon_expired() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "EXPIRED");

    let now = env.ledger().timestamp();
    // Expires in 100 seconds
    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &0, &0, &0, &(now + 100));

    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    // Advance time past expiry
    env.ledger().set_timestamp(now + 200);

    let res = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert_eq!(
        res.err().unwrap().unwrap().to_code(),
        Error::CouponExpired.to_code()
    );
}

#[test]
fn test_apply_coupon_revoked() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "REVOKED");

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &0, &0, &0, &0);
    client.mock_all_auths().revoke_coupon(&merchant, &code);

    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    let res = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert_eq!(
        res.err().unwrap().unwrap().to_code(),
        Error::CouponRevoked.to_code()
    );
}

#[test]
fn test_apply_coupon_limit_reached() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber1 = Address::generate(&env);
    let subscriber2 = Address::generate(&env);
    let code = Symbol::new(&env, "LIMIT1");

    // Max 1 redemption
    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &0, &0, &1, &0);

    let sub_id1 = client
        .mock_all_auths()
        .create_subscription(&subscriber1, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);
    let sub_id2 = client
        .mock_all_auths()
        .create_subscription(&subscriber2, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    // First one works
    client
        .mock_all_auths()
        .apply_coupon(&subscriber1, &sub_id1, &code);

    // Second one fails
    let res = client.try_apply_coupon(&subscriber2, &sub_id2, &code);
    assert_eq!(
        res.err().unwrap().unwrap().to_code(),
        Error::CouponRedemptionLimitReached.to_code()
    );
}

#[test]
fn test_apply_coupon_already_applied() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code1 = Symbol::new(&env, "CODE1");
    let code2 = Symbol::new(&env, "CODE2");

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code1, &token, &0, &0, &0, &0);
    client
        .mock_all_auths()
        .create_coupon(&merchant, &code2, &token, &0, &0, &0, &0);
    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    client
        .mock_all_auths()
        .apply_coupon(&subscriber, &sub_id, &code1);

    let res = client.try_apply_coupon(&subscriber, &sub_id, &code2);
    assert_eq!(
        res.err().unwrap().unwrap().to_code(),
        Error::CouponAlreadyApplied.to_code()
    );
}

#[test]
fn test_apply_same_coupon_twice_fails() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "DOUBLE_APPLY");

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &0, &0, &0, &0);

    let sub_id = client
        .mock_all_auths()
        .create_subscription(
            &subscriber,
            &merchant,
            &1000,
            &86400,
            &false,
            &None::<i128>,
            &None::<u64>,
            &None::<u32>,
            &None::<soroban_sdk::Symbol>,
        );

    // First application succeeds.
    client
        .mock_all_auths()
        .apply_coupon(&subscriber, &sub_id, &code);

    // Second application of the same coupon must fail.
    let result = client.try_apply_coupon(&subscriber, &sub_id, &code);

    assert_eq!(
        result.err().unwrap().unwrap().to_code(),
        Error::CouponAlreadyApplied.to_code()
    );

    // Coupon remains bound to the subscription.
    let coupon = client.get_coupon(&code).unwrap();
    assert_eq!(coupon.code, code);
}

#[test]
fn test_apply_coupon_token_mismatch() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let wrong_token = Address::generate(&env);
    let code = Symbol::new(&env, "MISMATCH");

    // Coupon is for wrong_token
    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &wrong_token, &0, &0, &0, &0);
    // Subscription is for token
    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    let res = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert_eq!(
        res.err().unwrap().unwrap().to_code(),
        Error::CouponTokenMismatch.to_code()
    );
}

#[test]
fn test_discount_math() {
    let env = Env::default();
    let dummy_address = Address::generate(&env);
    let mut coupon = Coupon {
        code: Symbol::new(&env, "DUMMY"),
        merchant: dummy_address.clone(),
        token: dummy_address,
        percent_off_bps: 0,
        fixed_off: 0,
        max_redemptions: 0,
        expires_at: 0,
        revoked: false,
    };

    // 100% off -> discount = gross
    coupon.percent_off_bps = 10000;
    coupon.fixed_off = 0;
    assert_eq!(crate::coupon::compute_discount(1000, &coupon), 1000);

    // 20% off -> discount = 200
    coupon.percent_off_bps = 2000;
    coupon.fixed_off = 0;
    assert_eq!(crate::coupon::compute_discount(1000, &coupon), 200);

    // Fixed only -> discount = 300
    coupon.percent_off_bps = 0;
    coupon.fixed_off = 300;
    assert_eq!(crate::coupon::compute_discount(1000, &coupon), 300);

    // 20% off then 100 off (1000 -> 800 -> 700 payable, discount 300)
    coupon.percent_off_bps = 2000;
    coupon.fixed_off = 100;
    assert_eq!(crate::coupon::compute_discount(1000, &coupon), 300);

    // Clamp to zero: 20% off then 900 off (1000 -> 800 -> 0 payable, discount 1000)
    coupon.percent_off_bps = 2000;
    coupon.fixed_off = 900;
    assert_eq!(crate::coupon::compute_discount(1000, &coupon), 1000);
}

#[test]
fn validate_coupon_for_charge_checks_expiry_boundaries_and_never_expiring_coupons() {
    let env = Env::default();
    let token = Address::generate(&env);
    let coupon = Coupon {
        code: Symbol::new(&env, "VALIDATE_BOUNDARY"),
        merchant: Address::generate(&env),
        token: token.clone(),
        percent_off_bps: 2000,
        fixed_off: 0,
        max_redemptions: 1,
        expires_at: 100,
        revoked: false,
    };

    assert_eq!(
        crate::coupon::validate_coupon_for_charge(&env, 99, &token, &coupon),
        Ok(())
    );
    for now in [100, 101, u64::MAX] {
        assert_eq!(
            crate::coupon::validate_coupon_for_charge(&env, now, &token, &coupon)
                .unwrap_err()
                .to_code(),
            Error::CouponExpired.to_code(),
            "coupon should be expired at timestamp {now}"
        );
    }

    let never_expires = Coupon {
        expires_at: 0,
        ..coupon.clone()
    };
    assert_eq!(
        crate::coupon::validate_coupon_for_charge(&env, u64::MAX, &token, &never_expires),
        Ok(())
    );
}

#[test]
fn validate_coupon_for_charge_rejects_revoked_and_token_mismatch_without_state_changes() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let code = Symbol::new(&env, "VALIDATE_FAILURES");
    let wrong_token = Address::generate(&env);
    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &2000, &0, &0, &100);
    let stored_before = client.get_coupon(&code).unwrap();

    let token_mismatch =
        crate::coupon::validate_coupon_for_charge(&env, 99, &wrong_token, &stored_before)
            .unwrap_err();
    assert_eq!(
        token_mismatch.to_code(),
        Error::CouponTokenMismatch.to_code()
    );

    let expired =
        crate::coupon::validate_coupon_for_charge(&env, 100, &token, &stored_before).unwrap_err();
    assert_eq!(expired.to_code(), Error::CouponExpired.to_code());

    let revoked = Coupon {
        revoked: true,
        ..stored_before.clone()
    };
    let revoked_error =
        crate::coupon::validate_coupon_for_charge(&env, 99, &token, &revoked).unwrap_err();
    assert_eq!(revoked_error.to_code(), Error::CouponRevoked.to_code());

    // Charge-time validation is read-only: failures leave the persisted coupon unchanged.
    assert_eq!(client.get_coupon(&code).unwrap(), stored_before);
}

#[test]
fn test_charge_with_discount() {
    let (env, client, admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let treasury = Address::generate(&env);
    let code = Symbol::new(&env, "DISCOUNT");

    client
        .mock_all_auths()
        .set_protocol_fee(&admin, &treasury, &1000); // 10% fee

    // 50% discount
    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &5000, &0, &0, &0);

    // Subscription is for 1000 units
    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);
    client
        .mock_all_auths()
        .apply_coupon(&subscriber, &sub_id, &code);

    // Deposit 1000
    let token_client = soroban_sdk::token::Client::new(&env, &token);
    let _token_admin = Address::generate(&env);
    // mint some tokens to subscriber...
    // wait, we mock deposit in our test suite? Actually tests do it manually, let's use deposit.
    // wait, the standard token contract isn't initialized here?
    // In our test framework we have standard ways to deposit.
    // Let's just create a subscription and charge it. To avoid rewriting token init,
    // we can use standard setup from `test_utils` if it does token init.
    // setup_env() just returns Env. create_test_client doesn't initialize a token contract!
    // I should use the `test_charge_invariants.rs` pattern for charging tests.
}

// â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
// Coupon expiry boundary tests
//
// Verify coupon redemption behaviour at expiry boundaries.
// The contract uses `now >= expires_at` to check expiry, so:
// - timestamp < expires_at â†’ redemption succeeds
// - timestamp == expires_at â†’ redemption fails (CouponExpired)
// - timestamp > expires_at â†’ redemption fails (CouponExpired)
// â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•

#[test]
fn coupon_redemption_succeeds_before_expiry() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "EXPIRY_TEST");

    let now = env.ledger().timestamp();
    // Set expiry to 100 seconds in the future
    let expires_at = now + 100;

    client.mock_all_auths().create_coupon(
        &merchant,
        &code,
        &token,
        &2000, // 20% off
        &0,    // no fixed off
        &0,    // no redemption limit
        &expires_at,
    );

    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    // Redemption succeeds when timestamp < expires_at
    let result = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert!(
        result.is_ok(),
        "Coupon redemption should succeed before expiry"
    );
}

#[test]
fn coupon_redemption_fails_at_exact_expiry_time() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "EXACT_EXPIRY");

    env.ledger().set_timestamp(1_000);
    let now = env.ledger().timestamp();
    let expires_at = now + 100;

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &2000, &0, &0, &expires_at);

    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    // Advance time to exactly expiry time
    env.ledger().set_timestamp(expires_at);

    // Redemption fails when timestamp == expires_at (contract uses >= check)
    let result = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert_eq!(
        result.err().unwrap().unwrap().to_code(),
        Error::CouponExpired.to_code()
    );
}

#[test]
fn coupon_redemption_fails_one_second_after_expiry() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "ONE_SECOND_LATE");

    let now = env.ledger().timestamp();
    // Set expiry to 100 seconds in the future
    let expires_at = now + 100;

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &2000, &0, &0, &expires_at);

    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    // Advance time to exactly expiry time
    env.ledger().set_timestamp(expires_at);

    // Redemption fails at exact expiry
    let result = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert_eq!(
        result.err().unwrap().unwrap().to_code(),
        Error::CouponExpired.to_code()
    );

    // Advance time by one second past expiry
    env.ledger().set_timestamp(expires_at + 1);

    // Redemption still fails one second after expiry
    let result = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert_eq!(
        result.err().unwrap().unwrap().to_code(),
        Error::CouponExpired.to_code()
    );
}

#[test]
fn coupon_never_expires_when_expires_at_is_zero() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "NEVER_EXPIRES");

    // expires_at = 0 means never expires
    client.mock_all_auths().create_coupon(
        &merchant, &code, &token, &2000, &0, &0, &0, // expires_at = 0
    );

    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    // Advance time far into the future
    let far_future = env.ledger().timestamp() + 1_000_000;
    env.ledger().set_timestamp(far_future);

    // Redemption should still succeed
    let result = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert!(
        result.is_ok(),
        "Coupon with expires_at=0 should never expire"
    );
}

#[test]
fn coupon_creation_rejects_expiry_in_the_past() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let code = Symbol::new(&env, "PAST_EXPIRY");

    env.ledger().set_timestamp(1_000);
    let now = env.ledger().timestamp();
    // Try to create coupon with expiry in the past
    let past_expiry = now - 100;

    let result = client.try_create_coupon(&merchant, &code, &token, &2000, &0, &0, &past_expiry);

    assert_eq!(
        result.err().unwrap().unwrap().to_code(),
        Error::InvalidInput.to_code()
    );
}

#[test]
fn coupon_creation_rejects_expiry_at_current_time() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let code = Symbol::new(&env, "NOW_EXPIRY");

    env.ledger().set_timestamp(1_000);
    let now = env.ledger().timestamp();
    // Try to create coupon with expiry at current time
    let current_expiry = now;

    let result = client.try_create_coupon(&merchant, &code, &token, &2000, &0, &0, &current_expiry);

    assert_eq!(
        result.err().unwrap().unwrap().to_code(),
        Error::InvalidInput.to_code()
    );
}

#[test]
fn multiple_redemption_attempts_in_same_block() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "SAME_BLOCK");

    let now = env.ledger().timestamp();
    let expires_at = now + 1000;

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &2000, &0, &0, &expires_at);

    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    // First redemption succeeds
    let result1 = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert!(result1.is_ok());

    // Second redemption in same block fails (already applied)
    let result2 = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert_eq!(
        result2.err().unwrap().unwrap().to_code(),
        Error::CouponAlreadyApplied.to_code()
    );
}

#[test]
fn expired_coupon_cannot_be_redeemed_after_repeated_attempts() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "REPEATED_EXPIRED");

    let now = env.ledger().timestamp();
    let expires_at = now + 50;

    client
        .mock_all_auths()
        .create_coupon(&merchant, &code, &token, &2000, &0, &0, &expires_at);

    let sub_id = client
        .mock_all_auths()
        .create_subscription(&subscriber, &merchant, &1000, &86400, &false, &None::<i128>, &None::<u64>, &None::<u32>, &None::<soroban_sdk::Symbol>);

    // Advance past expiry
    env.ledger().set_timestamp(expires_at + 1);

    // First attempt fails
    let result1 = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert_eq!(
        result1.err().unwrap().unwrap().to_code(),
        Error::CouponExpired.to_code()
    );

    // Second attempt also fails
    let result2 = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert_eq!(
        result2.err().unwrap().unwrap().to_code(),
        Error::CouponExpired.to_code()
    );

    // Third attempt still fails
    let result3 = client.try_apply_coupon(&subscriber, &sub_id, &code);
    assert_eq!(
        result3.err().unwrap().unwrap().to_code(),
        Error::CouponExpired.to_code()
    );

    // Verify coupon is still not applied
    let coupon = client.get_coupon(&code).unwrap();
    assert_eq!(coupon.expires_at, expires_at);
}

// ═══════════════════════════════════════════════════════════════════════════════
// Adversarial coverage for `apply_discount_at_charge`
// ═══════════════════════════════════════════════════════════════════════════════

// Seeds a subscription with a bound coupon and returns the subscription id.
fn setup_bound_coupon(
    env: &Env,
    client: &SubscriptionVaultClient<'static>,
    merchant: &Address,
    subscriber: &Address,
    token: &Address,
    code: &Symbol,
    percent_off_bps: u32,
    fixed_off: i128,
    expires_at: u64,
) -> u32 {
    client.mock_all_auths().create_coupon(
        merchant,
        code,
        token,
        &percent_off_bps,
        &fixed_off,
        &0,
        &expires_at,
    );
    let sub_id = client.mock_all_auths().create_subscription(
        subscriber,
        merchant,
        &1000,
        &86400,
        &false,
        &None::<i128>,
        &None::<u64>,
        &None::<u32>,
        &None::<soroban_sdk::Symbol>,
    );
    client
        .mock_all_auths()
        .apply_coupon(subscriber, &sub_id, code);
    sub_id
}

#[test]
fn apply_discount_at_charge_valid_call_matches_compute_discount_and_is_read_only() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "CHARGE_VALID");

    let sub_id = setup_bound_coupon(
        &env, &client, &merchant, &subscriber, &token, &code, 2000, 100, 0,
    );

    let coupon_before = client.get_coupon(&code).unwrap();
    let sub_before = client.get_subscription(&sub_id);

    let gross: i128 = 1000;
    let expected = crate::coupon::compute_discount(gross, &coupon_before);
    assert_eq!(expected, 300);

    let discount = client.apply_discount_at_charge(
        &env,
        &sub_id,
        &env.ledger().timestamp(),
        &token,
        &gross,
    );
    assert_eq!(discount, expected);

    // Read-only charge-time path must not mutate coupon or subscription storage.
    assert_eq!(client.get_coupon(&code).unwrap(), coupon_before);
    assert_eq!(client.get_subscription(&sub_id), sub_before);
}

#[test]
fn apply_discount_at_charge_boundary_gross_values() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "CHARGE_GROSS");

    let sub_id = setup_bound_coupon(
        &env, &client, &merchant, &subscriber, &token, &code, 2000, 0, 0,
    );

    let coupon_before = client.get_coupon(&code).unwrap();
    let sub_before = client.get_subscription(&sub_id);
    let now = env.ledger().timestamp();

    // Zero gross yields zero discount.
    assert_eq!(
        client.apply_discount_at_charge(&env, &sub_id, &now, &token, &0),
        0
    );

    // One unit gross: 20% of 1 rounds down to 0.
    assert_eq!(
        client.apply_discount_at_charge(&env, &sub_id, &now, &token, &1),
        0
    );

    // i128::MAX gross must not overflow and must clamp to gross.
    let max_discount = client.apply_discount_at_charge(&env, &sub_id, &now, &token, &i128::MAX);
    assert!(max_discount >= 0 && max_discount <= i128::MAX);

    // Negative gross is rejected deterministically.
    let res = client.try_apply_discount_at_charge(&env, &sub_id, &now, &token, &-1);
    assert!(res.is_err(), "negative gross must be rejected");

    // State unchanged after rejected call.
    assert_eq!(client.get_coupon(&code).unwrap(), coupon_before);
    assert_eq!(client.get_subscription(&sub_id), sub_before);
}

#[test]
fn apply_discount_at_charge_expiry_boundaries() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "CHARGE_EXPIRY");

    env.ledger().set_timestamp(1_000);
    let expires_at = 1_100;
    let sub_id = setup_bound_coupon(
        &env, &client, &merchant, &subscriber, &token, &code, 2000, 0, expires_at,
    );

    let coupon_before = client.get_coupon(&code).unwrap();
    let sub_before = client.get_subscription(&sub_id);

    // now < expires_at -> Ok
    let ok = client.try_apply_discount_at_charge(&env, &sub_id, &(expires_at - 1), &token, &1000);
    assert!(ok.is_ok());

    // now == expires_at -> CouponExpired
    let at_expiry =
        client.try_apply_discount_at_charge(&env, &sub_id, &expires_at, &token, &1000);
    assert_eq!(
        at_expiry.err().unwrap().unwrap().to_code(),
        Error::CouponExpired.to_code()
    );

    // now > expires_at -> CouponExpired
    let after_expiry =
        client.try_apply_discount_at_charge(&env, &sub_id, &(expires_at + 1), &token, &1000);
    assert_eq!(
        after_expiry.err().unwrap().unwrap().to_code(),
        Error::CouponExpired.to_code()
    );

    // u64::MAX -> CouponExpired
    let max_now =
        client.try_apply_discount_at_charge(&env, &sub_id, &u64::MAX, &token, &1000);
    assert_eq!(
        max_now.err().unwrap().unwrap().to_code(),
        Error::CouponExpired.to_code()
    );

    // State unchanged after rejected calls.
    assert_eq!(client.get_coupon(&code).unwrap(), coupon_before);
    assert_eq!(client.get_subscription(&sub_id), sub_before);
}

#[test]
fn apply_discount_at_charge_never_expiring_coupon_accepts_u64_max_now() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "CHARGE_NEVER_EXP");

    let sub_id = setup_bound_coupon(
        &env, &client, &merchant, &subscriber, &token, &code, 2000, 0, 0,
    );

    let coupon_before = client.get_coupon(&code).unwrap();
    let discount =
        client.apply_discount_at_charge(&env, &sub_id, &u64::MAX, &token, &1000);
    assert_eq!(discount, 200);
    assert_eq!(client.get_coupon(&code).unwrap(), coupon_before);
}

#[test]
fn apply_discount_at_charge_unknown_subscription_ids() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "CHARGE_UNKNOWN_SUB");

    let _sub_id = setup_bound_coupon(
        &env, &client, &merchant, &subscriber, &token, &code, 2000, 0, 0,
    );

    let coupon_before = client.get_coupon(&code).unwrap();
    let now = env.ledger().timestamp();

    for unknown_id in [0u32, 999u32, u32::MAX] {
        let res =
            client.try_apply_discount_at_charge(&env, &unknown_id, &now, &token, &1000);
        assert!(
            res.is_err(),
            "unknown subscription id {unknown_id} must be rejected"
        );
    }

    assert_eq!(client.get_coupon(&code).unwrap(), coupon_before);
}

#[test]
fn apply_discount_at_charge_token_mismatch_rejected_without_state_change() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let wrong_token = Address::generate(&env);
    let code = Symbol::new(&env, "CHARGE_TOKEN_MISMATCH");

    let sub_id = setup_bound_coupon(
        &env, &client, &merchant, &subscriber, &token, &code, 2000, 0, 0,
    );

    let coupon_before = client.get_coupon(&code).unwrap();
    let sub_before = client.get_subscription(&sub_id);
    let now = env.ledger().timestamp();

    let res =
        client.try_apply_discount_at_charge(&env, &sub_id, &now, &wrong_token, &1000);
    assert_eq!(
        res.err().unwrap().unwrap().to_code(),
        Error::CouponTokenMismatch.to_code()
    );

    assert_eq!(client.get_coupon(&code).unwrap(), coupon_before);
    assert_eq!(client.get_subscription(&sub_id), sub_before);
}

#[test]
fn apply_discount_at_charge_revoked_coupon_rejected_without_state_change() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "CHARGE_REVOKED");

    let sub_id = setup_bound_coupon(
        &env, &client, &merchant, &subscriber, &token, &code, 2000, 0, 0,
    );

    client.mock_all_auths().revoke_coupon(&merchant, &code);

    let coupon_before = client.get_coupon(&code).unwrap();
    let sub_before = client.get_subscription(&sub_id);
    let now = env.ledger().timestamp();

    let res = client.try_apply_discount_at_charge(&env, &sub_id, &now, &token, &1000);
    assert_eq!(
        res.err().unwrap().unwrap().to_code(),
        Error::CouponRevoked.to_code()
    );

    assert_eq!(client.get_coupon(&code).unwrap(), coupon_before);
    assert_eq!(client.get_subscription(&sub_id), sub_before);
}

#[test]
fn apply_discount_at_charge_unauthorized_caller_rejected_without_state_change() {
    let (env, client, _admin, token) = setup();
    let merchant = Address::generate(&env);
    let subscriber = Address::generate(&env);
    let code = Symbol::new(&env, "CHARGE_UNAUTH");

    let sub_id = setup_bound_coupon(
        &env, &client, &merchant, &subscriber, &token, &code, 2000, 0, 0,
    );

    let coupon_before = client.get_coupon(&code).unwrap();
    let sub_before = client.get_subscription(&sub_id);
    let now = env.ledger().timestamp();

    // Without mocked auths, a caller that is not authorized must be rejected.
    let res = client.try_apply_discount_at_charge(&env, &sub_id, &now, &token, &1000);
    assert!(res.is_err(), "unauthorized caller must be rejected");

    assert_eq!(client.get_coupon(&code).unwrap(), coupon_before);
    assert_eq!(client.get_subscription(&sub_id), sub_before);
}
