#![cfg(test)]

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Ledger},
    token::{Client as TokenClient, StellarAssetClient},
    vec, Address, Env,
};

// ----------------------------------------------------------------
// Test helpers — shared setup used across all tests
// ----------------------------------------------------------------

struct TestEnv {
    env:          Env,
    contract:     InvoiceLiquidityContractClient<'static>,
    token:        TokenClient<'static>,
    xlm_token:    TokenClient<'static>,
    freelancer:   Address,
    payer:        Address,
    funder:       Address,
    usdc_address: Address,
    xlm_address:  Address,
}

const INVOICE_AMOUNT:  i128 = 1_000_000_000; // 100 USDC / 100 XLM in stroops
const DISCOUNT_RATE:   u32  = 300;            // 3.00%
const DUE_DATE_OFFSET: u64  = 60 * 60 * 24 * 30; // 30 days

fn setup() -> TestEnv {
    let env = Env::default();
    env.mock_all_auths();

    // ---- Deploy mock USDC token ----
    let usdc_admin = Address::generate(&env);
    let usdc_id    = env.register_stellar_asset_contract_v2(usdc_admin.clone());
    let usdc_address = usdc_id.address();
    let token        = TokenClient::new(&env, &usdc_address);
    let token_admin  = StellarAssetClient::new(&env, &usdc_address);

    // ---- Deploy mock XLM SAC token ----
    let xlm_admin   = Address::generate(&env);
    let xlm_id      = env.register_stellar_asset_contract_v2(xlm_admin.clone());
    let xlm_address = xlm_id.address();
    let xlm_token   = TokenClient::new(&env, &xlm_address);
    let xlm_admin_client = StellarAssetClient::new(&env, &xlm_address);

    // ---- Generate test wallets ----
    let freelancer = Address::generate(&env);
    let payer      = Address::generate(&env);
    let funder     = Address::generate(&env);

    // ---- Mint tokens ----
    token_admin.mint(&funder, &(INVOICE_AMOUNT * 10));
    token_admin.mint(&payer,  &(INVOICE_AMOUNT * 10));
    xlm_admin_client.mint(&funder, &(INVOICE_AMOUNT * 10));
    xlm_admin_client.mint(&payer,  &(INVOICE_AMOUNT * 10));

    // ---- Deploy ILN contract ----
    let contract_id = env.register(InvoiceLiquidityContract, ());
    let contract    = InvoiceLiquidityContractClient::new(&env, &contract_id);

    // Initialize with both USDC and XLM SAC
    contract.initialize(&vec![&env, usdc_address.clone(), xlm_address.clone()]);

    // ---- Set ledger timestamp ----
    let mut ledger_info = env.ledger().get();
    ledger_info.timestamp = 1_700_000_000;
    env.ledger().set(ledger_info);

    TestEnv { env, contract, token, xlm_token, freelancer, payer, funder, usdc_address, xlm_address }
}

fn submit_usdc_invoice(t: &TestEnv) -> u64 {
    let due_date = t.env.ledger().timestamp() + DUE_DATE_OFFSET;
    t.contract.submit_invoice(
        &t.freelancer, &t.payer, &INVOICE_AMOUNT, &due_date, &DISCOUNT_RATE, &t.usdc_address,
    )
}

fn submit_xlm_invoice(t: &TestEnv) -> u64 {
    let due_date = t.env.ledger().timestamp() + DUE_DATE_OFFSET;
    t.contract.submit_invoice(
        &t.freelancer, &t.payer, &INVOICE_AMOUNT, &due_date, &DISCOUNT_RATE, &t.xlm_address,
    )
}

// ----------------------------------------------------------------
// submit_invoice — happy path
// ----------------------------------------------------------------

#[test]
fn test_submit_invoice_returns_id() {
    let t = setup();
    assert_eq!(submit_usdc_invoice(&t), 1);
}

#[test]
fn test_submit_invoice_stores_correct_fields() {
    let t = setup();
    let due_date = t.env.ledger().timestamp() + DUE_DATE_OFFSET;

    let id = t.contract.submit_invoice(
        &t.freelancer, &t.payer, &INVOICE_AMOUNT, &due_date, &DISCOUNT_RATE, &t.usdc_address,
    );

    let invoice = t.contract.get_invoice(&id);

    assert_eq!(invoice.id,            id);
    assert_eq!(invoice.freelancer,    t.freelancer);
    assert_eq!(invoice.payer,         t.payer);
    assert_eq!(invoice.amount,        INVOICE_AMOUNT);
    assert_eq!(invoice.due_date,      due_date);
    assert_eq!(invoice.discount_rate, DISCOUNT_RATE);
    assert_eq!(invoice.status,        InvoiceStatus::Pending);
    assert_eq!(invoice.token,         t.usdc_address);
    assert!(invoice.funder.is_none());
    assert!(invoice.funded_at.is_none());
}

#[test]
fn test_submit_multiple_invoices_increment_ids() {
    let t = setup();
    assert_eq!(submit_usdc_invoice(&t), 1);
    assert_eq!(submit_usdc_invoice(&t), 2);
    assert_eq!(submit_usdc_invoice(&t), 3);
}

// ----------------------------------------------------------------
// submit_invoice — validation errors
// ----------------------------------------------------------------

#[test]
fn test_submit_rejects_zero_amount() {
    let t = setup();
    let due_date = t.env.ledger().timestamp() + DUE_DATE_OFFSET;
    let result = t.contract.try_submit_invoice(
        &t.freelancer, &t.payer, &0, &due_date, &DISCOUNT_RATE, &t.usdc_address,
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidAmount)));
}

#[test]
fn test_submit_rejects_negative_amount() {
    let t = setup();
    let due_date = t.env.ledger().timestamp() + DUE_DATE_OFFSET;
    let result = t.contract.try_submit_invoice(
        &t.freelancer, &t.payer, &-1, &due_date, &DISCOUNT_RATE, &t.usdc_address,
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidAmount)));
}

#[test]
fn test_submit_rejects_past_due_date() {
    let t = setup();
    let past = t.env.ledger().timestamp() - 1;
    let result = t.contract.try_submit_invoice(
        &t.freelancer, &t.payer, &INVOICE_AMOUNT, &past, &DISCOUNT_RATE, &t.usdc_address,
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidDueDate)));
}

#[test]
fn test_submit_rejects_zero_discount_rate() {
    let t = setup();
    let due_date = t.env.ledger().timestamp() + DUE_DATE_OFFSET;
    let result = t.contract.try_submit_invoice(
        &t.freelancer, &t.payer, &INVOICE_AMOUNT, &due_date, &0, &t.usdc_address,
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidDiscountRate)));
}

#[test]
fn test_submit_rejects_discount_rate_above_50_percent() {
    let t = setup();
    let due_date = t.env.ledger().timestamp() + DUE_DATE_OFFSET;
    let result = t.contract.try_submit_invoice(
        &t.freelancer, &t.payer, &INVOICE_AMOUNT, &due_date, &5_001, &t.usdc_address,
    );
    assert_eq!(result, Err(Ok(ContractError::InvalidDiscountRate)));
}

#[test]
fn test_submit_rejects_unapproved_token() {
    let t = setup();
    let due_date      = t.env.ledger().timestamp() + DUE_DATE_OFFSET;
    let random_token  = Address::generate(&t.env);
    let result = t.contract.try_submit_invoice(
        &t.freelancer, &t.payer, &INVOICE_AMOUNT, &due_date, &DISCOUNT_RATE, &random_token,
    );
    assert_eq!(result, Err(Ok(ContractError::UnapprovedToken)));
}

// ----------------------------------------------------------------
// fund_invoice — happy path (USDC)
// ----------------------------------------------------------------

#[test]
fn test_fund_invoice_transfers_correct_amounts() {
    let t = setup();
    let id = submit_usdc_invoice(&t);

    let funder_before     = t.token.balance(&t.funder);
    let freelancer_before = t.token.balance(&t.freelancer);

    t.contract.fund_invoice(&t.funder, &id);

    let discount       = INVOICE_AMOUNT * DISCOUNT_RATE as i128 / 10_000;
    let freelancer_out = INVOICE_AMOUNT - discount;

    assert_eq!(funder_before - t.token.balance(&t.funder), INVOICE_AMOUNT);
    assert_eq!(t.token.balance(&t.freelancer) - freelancer_before, freelancer_out);
}

#[test]
fn test_fund_invoice_updates_status_to_funded() {
    let t = setup();
    let id = submit_usdc_invoice(&t);
    t.contract.fund_invoice(&t.funder, &id);
    let invoice = t.contract.get_invoice(&id);
    assert_eq!(invoice.status, InvoiceStatus::Funded);
    assert_eq!(invoice.funder, Some(t.funder.clone()));
    assert!(invoice.funded_at.is_some());
}

#[test]
fn test_fund_invoice_sets_funded_at_timestamp() {
    let t = setup();
    let id  = submit_usdc_invoice(&t);
    let now = t.env.ledger().timestamp();
    t.contract.fund_invoice(&t.funder, &id);
    assert_eq!(t.contract.get_invoice(&id).funded_at, Some(now));
}

// ----------------------------------------------------------------
// fund_invoice — error cases
// ----------------------------------------------------------------

#[test]
fn test_fund_nonexistent_invoice_fails() {
    let t = setup();
    assert_eq!(
        t.contract.try_fund_invoice(&t.funder, &999),
        Err(Ok(ContractError::InvoiceNotFound))
    );
}

#[test]
fn test_fund_already_funded_invoice_fails() {
    let t = setup();
    let id = submit_usdc_invoice(&t);
    t.contract.fund_invoice(&t.funder, &id);
    let second = Address::generate(&t.env);
    assert_eq!(
        t.contract.try_fund_invoice(&second, &id),
        Err(Ok(ContractError::AlreadyFunded))
    );
}

// ----------------------------------------------------------------
// mark_paid — happy path (USDC)
// ----------------------------------------------------------------

#[test]
fn test_mark_paid_releases_full_amount_to_lp() {
    let t = setup();
    let id = submit_usdc_invoice(&t);
    t.contract.fund_invoice(&t.funder, &id);

    let before = t.token.balance(&t.funder);
    t.contract.mark_paid(&id);

    let discount = INVOICE_AMOUNT * DISCOUNT_RATE as i128 / 10_000;
    assert_eq!(t.token.balance(&t.funder) - before, INVOICE_AMOUNT + discount);
}

#[test]
fn test_mark_paid_updates_status() {
    let t = setup();
    let id = submit_usdc_invoice(&t);
    t.contract.fund_invoice(&t.funder, &id);
    t.contract.mark_paid(&id);
    assert_eq!(t.contract.get_invoice(&id).status, InvoiceStatus::Paid);
}

#[test]
fn test_full_lifecycle_lp_earns_correct_yield() {
    let t = setup();
    let id    = submit_usdc_invoice(&t);
    let start = t.token.balance(&t.funder);
    t.contract.fund_invoice(&t.funder, &id);
    t.contract.mark_paid(&id);
    let expected = INVOICE_AMOUNT * DISCOUNT_RATE as i128 / 10_000;
    assert_eq!(t.token.balance(&t.funder) - start, expected);
}

#[test]
fn test_full_lifecycle_payer_balance_reduces_correctly() {
    let t = setup();
    let id    = submit_usdc_invoice(&t);
    let start = t.token.balance(&t.payer);
    t.contract.fund_invoice(&t.funder, &id);
    t.contract.mark_paid(&id);
    assert_eq!(start - t.token.balance(&t.payer), INVOICE_AMOUNT);
}

// ----------------------------------------------------------------
// mark_paid — error cases
// ----------------------------------------------------------------

#[test]
fn test_mark_paid_on_pending_invoice_fails() {
    let t = setup();
    let id = submit_usdc_invoice(&t);
    assert_eq!(t.contract.try_mark_paid(&id), Err(Ok(ContractError::NotFunded)));
}

#[test]
fn test_mark_paid_twice_fails() {
    let t = setup();
    let id = submit_usdc_invoice(&t);
    t.contract.fund_invoice(&t.funder, &id);
    t.contract.mark_paid(&id);
    assert_eq!(t.contract.try_mark_paid(&id), Err(Ok(ContractError::AlreadyPaid)));
}

#[test]
fn test_mark_paid_nonexistent_invoice_fails() {
    let t = setup();
    assert_eq!(t.contract.try_mark_paid(&999), Err(Ok(ContractError::InvoiceNotFound)));
}

// ----------------------------------------------------------------
// XLM invoice tests
// ----------------------------------------------------------------

#[test]
fn test_xlm_submit_invoice_stores_correct_token() {
    let t  = setup();
    let id = submit_xlm_invoice(&t);
    assert_eq!(t.contract.get_invoice(&id).token, t.xlm_address);
}

#[test]
fn test_xlm_fund_invoice_transfers_correct_amounts() {
    let t = setup();
    let id = submit_xlm_invoice(&t);

    let funder_before     = t.xlm_token.balance(&t.funder);
    let freelancer_before = t.xlm_token.balance(&t.freelancer);

    t.contract.fund_invoice(&t.funder, &id);

    let discount       = INVOICE_AMOUNT * DISCOUNT_RATE as i128 / 10_000;
    let freelancer_out = INVOICE_AMOUNT - discount;

    assert_eq!(funder_before - t.xlm_token.balance(&t.funder), INVOICE_AMOUNT);
    assert_eq!(t.xlm_token.balance(&t.freelancer) - freelancer_before, freelancer_out);
}

#[test]
fn test_xlm_mark_paid_releases_full_amount_to_lp() {
    let t = setup();
    let id = submit_xlm_invoice(&t);
    t.contract.fund_invoice(&t.funder, &id);

    let before = t.xlm_token.balance(&t.funder);
    t.contract.mark_paid(&id);

    let discount = INVOICE_AMOUNT * DISCOUNT_RATE as i128 / 10_000;
    assert_eq!(t.xlm_token.balance(&t.funder) - before, INVOICE_AMOUNT + discount);
}

#[test]
fn test_xlm_full_lifecycle() {
    let t = setup();
    let id    = submit_xlm_invoice(&t);
    let start = t.xlm_token.balance(&t.funder);

    t.contract.fund_invoice(&t.funder, &id);
    t.contract.mark_paid(&id);

    let invoice  = t.contract.get_invoice(&id);
    let expected = INVOICE_AMOUNT * DISCOUNT_RATE as i128 / 10_000;

    assert_eq!(invoice.status, InvoiceStatus::Paid);
    assert_eq!(t.xlm_token.balance(&t.funder) - start, expected);
}

#[test]
fn test_xlm_usdc_invoices_independent() {
    let t = setup();

    let xlm_id  = submit_xlm_invoice(&t);
    let usdc_id = submit_usdc_invoice(&t);

    t.contract.fund_invoice(&t.funder, &xlm_id);
    t.contract.fund_invoice(&t.funder, &usdc_id);

    t.contract.mark_paid(&xlm_id);
    t.contract.mark_paid(&usdc_id);

    assert_eq!(t.contract.get_invoice(&xlm_id).status,  InvoiceStatus::Paid);
    assert_eq!(t.contract.get_invoice(&usdc_id).status, InvoiceStatus::Paid);
}
