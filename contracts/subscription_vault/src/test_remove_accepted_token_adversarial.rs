#![cfg(test)]

//! Adversarial coverage for `remove_accepted_token` (issue #993).
//!
//! `remove_accepted_token` guards the vault's accepted-token set, so every
//! branch matters:
//!
//! * a valid admin removal clears the token and its decimals entry;
//! * the default token must stay un-removable (`InvalidInput`);
//! * a non-admin caller is rejected (`Forbidden`) before any state changes;
//! * an uninitialised vault reports `NotInitialized` instead of panicking;
//! * removals share the `AcceptedTokens` config cooldown with additions, so
//!   a second mutation inside the window is rejected (`CooldownActive`)
//!   and succeeds once the window elapses;
//! * removing a token that was never accepted is a no-op, and removing the
//!   same token twice is idempotent;
//! * after an admin rotation the former admin loses removal rights.
//!
//! The tests read state through the internal helpers inside the vault's
//! storage context, following the pattern of `test_admin_get_token.rs`.

use crate::admin::{
    get_token_decimals, is_token_accepted, list_accepted_tokens, CONFIG_COOLDOWN_SECS,
};
use crate::test_utils::setup::TestEnv;
use crate::types::Error;
use crate::{SubscriptionVault, SubscriptionVaultClient};
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::{Address, Env};

/// Read accepted-token state through the internal helpers inside the vault's
/// storage context.
fn accepted(env: &Env, client: &SubscriptionVaultClient, token: &Address) -> bool {
    env.as_contract(&client.address, || is_token_accepted(env, token))
}

fn decimals(env: &Env, client: &SubscriptionVaultClient, token: &Address) -> Result<u32, Error> {
    env.as_contract(&client.address, || get_token_decimals(env, token))
}

fn accepted_count(env: &Env, client: &SubscriptionVaultClient) -> u32 {
    env.as_contract(&client.address, || list_accepted_tokens(env).len() as u32)
}

#[test]
fn removing_a_non_default_accepted_token_clears_it_and_its_decimals() {
    let te = TestEnv::default();
    let other = Address::generate(&te.env);

    te.client.add_accepted_token(&te.admin, &other, &7u32);
    assert!(accepted(&te.env, &te.client, &other));
    assert_eq!(accepted_count(&te.env, &te.client), 2);

    // Add and remove share the "AcceptedTokens" cooldown key, so space them out.
    te.jump(CONFIG_COOLDOWN_SECS + 1);
    te.client.remove_accepted_token(&te.admin, &other);

    assert!(!accepted(&te.env, &te.client, &other));
    assert_eq!(decimals(&te.env, &te.client, &other), Err(Error::NotFound));
    assert_eq!(accepted_count(&te.env, &te.client), 1);
    assert!(accepted(&te.env, &te.client, &te.token));
}

#[test]
fn the_default_token_cannot_be_removed() {
    let te = TestEnv::default();
    let before = accepted_count(&te.env, &te.client);

    let res = te.client.try_remove_accepted_token(&te.admin, &te.token);

    assert_eq!(res, Err(Ok(Error::InvalidInput)));
    assert!(accepted(&te.env, &te.client, &te.token));
    assert_eq!(decimals(&te.env, &te.client, &te.token), Ok(6));
    assert_eq!(accepted_count(&te.env, &te.client), before);
}

#[test]
fn a_non_admin_cannot_remove_a_token() {
    let te = TestEnv::default();
    let other = Address::generate(&te.env);
    te.client.add_accepted_token(&te.admin, &other, &7u32);

    let stranger = Address::generate(&te.env);
    let res = te.client.try_remove_accepted_token(&stranger, &other);

    assert_eq!(res, Err(Ok(Error::Forbidden)));
    assert!(accepted(&te.env, &te.client, &other));
    assert_eq!(decimals(&te.env, &te.client, &other), Ok(7));
    assert_eq!(accepted_count(&te.env, &te.client), 2);
}

#[test]
fn removal_from_an_uninitialized_vault_is_rejected() {
    let env = Env::default();
    env.mock_all_auths();
    let contract_id = env.register(SubscriptionVault, ());
    let client = SubscriptionVaultClient::new(&env, &contract_id);
    let admin = Address::generate(&env);
    let token = Address::generate(&env);

    let res = client.try_remove_accepted_token(&admin, &token);

    assert_eq!(res, Err(Ok(Error::NotInitialized)));
}

#[test]
fn removal_is_blocked_during_the_cooldown_and_succeeds_after_it() {
    let te = TestEnv::default();
    te.env.ledger().set_timestamp(1_000_000);
    let other = Address::generate(&te.env);

    te.client.add_accepted_token(&te.admin, &other, &6u32);
    assert!(accepted(&te.env, &te.client, &other));

    // Second mutation within the cooldown window must be rejected.
    let res = te.client.try_remove_accepted_token(&te.admin, &other);
    assert_eq!(res, Err(Ok(Error::CooldownActive)));
    assert!(accepted(&te.env, &te.client, &other));
    assert_eq!(decimals(&te.env, &te.client, &other), Ok(6));

    // After the cooldown elapses the removal succeeds.
    te.jump(CONFIG_COOLDOWN_SECS + 1);
    te.client.remove_accepted_token(&te.admin, &other);
    assert!(!accepted(&te.env, &te.client, &other));
}

#[test]
fn removing_an_unknown_token_is_a_noop() {
    let te = TestEnv::default();
    let other = Address::generate(&te.env);
    te.client.add_accepted_token(&te.admin, &other, &7u32);
    te.jump(CONFIG_COOLDOWN_SECS + 1);
    let before = accepted_count(&te.env, &te.client);

    let unknown = Address::generate(&te.env);
    te.client.remove_accepted_token(&te.admin, &unknown);

    assert!(!accepted(&te.env, &te.client, &unknown));
    assert_eq!(
        decimals(&te.env, &te.client, &unknown),
        Err(Error::NotFound)
    );
    assert_eq!(accepted_count(&te.env, &te.client), before);
    assert!(accepted(&te.env, &te.client, &other));
}

#[test]
fn removing_the_same_token_twice_is_idempotent() {
    let te = TestEnv::default();
    let other = Address::generate(&te.env);
    te.client.add_accepted_token(&te.admin, &other, &7u32);
    te.jump(CONFIG_COOLDOWN_SECS + 1);

    te.client.remove_accepted_token(&te.admin, &other);
    assert!(!accepted(&te.env, &te.client, &other));

    // The second removal is a separate mutation, so it needs its own
    // cooldown window before it is accepted.
    te.jump(CONFIG_COOLDOWN_SECS + 1);
    te.client.remove_accepted_token(&te.admin, &other);
    assert!(!accepted(&te.env, &te.client, &other));
    assert_eq!(accepted_count(&te.env, &te.client), 1);
}

#[test]
fn a_former_admin_cannot_remove_tokens_after_rotation() {
    let te = TestEnv::default();
    let other = Address::generate(&te.env);
    te.client.add_accepted_token(&te.admin, &other, &7u32);

    let new_admin = Address::generate(&te.env);
    te.client.rotate_admin(&te.admin, &new_admin, &0);
    te.jump(CONFIG_COOLDOWN_SECS + 1);

    let res = te.client.try_remove_accepted_token(&te.admin, &other);
    assert_eq!(res, Err(Ok(Error::Forbidden)));
    assert!(accepted(&te.env, &te.client, &other));

    // The new admin can remove it.
    te.client.remove_accepted_token(&new_admin, &other);
    assert!(!accepted(&te.env, &te.client, &other));
}
