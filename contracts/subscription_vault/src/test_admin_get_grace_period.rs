//! Adversarial tests for `admin::get_grace_period` (issue #986).
//!
//! Covers valid reads, boundary values, purity/idempotency, uninitialized
//! contract behavior, and authorization-related failure paths on the
//! surrounding admin surface (`do_set_grace_period`).

use crate::admin::{self, DataKey};
use crate::test_utils::setup::{create_test_client, setup_env, TestEnv};
use crate::Error;
use soroban_sdk::testutils::Address as _;
use soroban_sdk::{Address, Env};

/// Default grace period configured by `init` (7 days, in seconds).
const DEFAULT_GRACE_PERIOD: u64 = 7 * 24 * 60 * 60;

/// Reads the raw `DataKey::GracePeriod` instance storage entry, if present.
fn raw_grace_period(env: &Env) -> Option<u64> {
    env.as_contract(&env.current_contract_address(), || {
        env.storage().instance().get(&DataKey::GracePeriod)
    })
}

#[test]
fn get_grace_period_returns_default_after_init() {
    let TestEnv { env, client, .. } = setup_env();

    let grace = client.get_grace_period();
    assert_eq!(grace, DEFAULT_GRACE_PERIOD);
    assert_eq!(raw_grace_period(&env), Some(DEFAULT_GRACE_PERIOD));
}

#[test]
fn get_grace_period_returns_configured_value_after_set() {
    let TestEnv { env, client, .. } = setup_env();

    let new_grace: u64 = 3 * 24 * 60 * 60;
    client.do_set_grace_period(&new_grace);

    assert_eq!(client.get_grace_period(), new_grace);
    assert_eq!(raw_grace_period(&env), Some(new_grace));
}

#[test]
fn get_grace_period_accepts_zero_boundary() {
    let TestEnv { env, client, .. } = setup_env();

    client.do_set_grace_period(&0);

    assert_eq!(client.get_grace_period(), 0);
    assert_eq!(raw_grace_period(&env), Some(0));
}

#[test]
fn get_grace_period_accepts_u64_max_boundary() {
    let TestEnv { env, client, .. } = setup_env();

    client.do_set_grace_period(&u64::MAX);

    assert_eq!(client.get_grace_period(), u64::MAX);
    assert_eq!(raw_grace_period(&env), Some(u64::MAX));
}

#[test]
fn get_grace_period_returns_zero_on_uninitialized_contract() {
    // Build a client against a fresh contract without calling `init`.
    let env = Env::default();
    env.mock_all_auths();
    let client = create_test_client(&env);

    // `get_grace_period` uses `unwrap_or(0)` so an unset entry yields Ok(0).
    assert_eq!(client.get_grace_period(), 0);
    assert_eq!(raw_grace_period(&env), None);
}

#[test]
fn get_grace_period_is_pure_and_idempotent() {
    let TestEnv { env, client, .. } = setup_env();

    let configured: u64 = 1_234_567;
    client.do_set_grace_period(&configured);

    let before = raw_grace_period(&env);
    assert_eq!(before, Some(configured));

    // Repeated reads must return the same value and never mutate storage.
    for _ in 0..5 {
        assert_eq!(client.get_grace_period(), configured);
    }

    assert_eq!(raw_grace_period(&env), before);
}

#[test]
fn get_grace_period_requires_no_authorization() {
    // No `mock_all_auths` here: a read-only getter must not require auth and
    // must not panic when called without mocked authorization.
    let env = Env::default();
    let client = create_test_client(&env);

    // Uninitialized contract: still safe, returns 0.
    assert_eq!(client.get_grace_period(), 0);
}

#[test]
fn do_set_grace_period_rejects_non_admin_and_preserves_state() {
    let TestEnv { env, client, .. } = setup_env();

    let original = client.get_grace_period();
    let original_raw = raw_grace_period(&env);
    assert_eq!(original, DEFAULT_GRACE_PERIOD);
    assert_eq!(original_raw, Some(DEFAULT_GRACE_PERIOD));

    // A non-admin caller attempting to change the grace period must be
    // rejected with `Error::Forbidden`.
    let attacker = Address::generate(&env);
    let result = client
        .mock_auths(&[])
        .try_do_set_grace_period(&attacker, &999);

    // Depending on the auth wiring, the host rejects the call before the
    // contract body runs, or the contract returns Forbidden. Either way the
    // operation must fail and state must be unchanged.
    match result {
        Ok(_) => panic!("non-admin must not be able to set grace period"),
        Err(Ok(err)) => assert_eq!(err, Error::Forbidden),
        Err(Err(_)) => { /* host-level auth rejection */ }
    }

    // State must be unchanged after the rejected call.
    assert_eq!(client.get_grace_period(), original);
    assert_eq!(raw_grace_period(&env), original_raw);
}

#[test]
fn do_set_grace_period_without_auth_is_rejected_and_preserves_state() {
    let env = Env::default();
    let client = create_test_client(&env);

    // Initialize with mocked auth so the contract has a known grace period.
    env.mock_all_auths();
    client.init(&Address::generate(&env), &DEFAULT_GRACE_PERIOD);
    let original = client.get_grace_period();
    let original_raw = raw_grace_period(&env);
    assert_eq!(original, DEFAULT_GRACE_PERIOD);

    // Now attempt to set the grace period without any authorization.
    let result = client
        .mock_auths(&[])
        .try_do_set_grace_period(&555);

    match result {
        Ok(_) => panic!("unauthenticated call must be rejected"),
        Err(Ok(err)) => assert_eq!(err, Error::Forbidden),
        Err(Err(_)) => { /* host-level auth rejection */ }
    }

    // Grace period must remain unchanged after the rejected call.
    assert_eq!(client.get_grace_period(), original);
    assert_eq!(raw_grace_period(&env), original_raw);
}

#[test]
fn admin_module_get_grace_period_matches_client_getter() {
    let TestEnv { env, client, .. } = setup_env();

    let configured: u64 = 42;
    client.do_set_grace_period(&configured);

    // Direct module-level read must agree with the client getter.
    let direct = env.as_contract(&env.current_contract_address(), || {
        admin::get_grace_period(&env)
    });
    assert_eq!(direct, configured);
    assert_eq!(client.get_grace_period(), direct);
}