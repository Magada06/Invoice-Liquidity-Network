#![no_std]

mod errors;
mod invoice;

use soroban_sdk::{
    contract, contractimpl,
    token::Client as TokenClient,
    Address, Env, Vec,
};

use errors::ContractError;
use invoice::{
    invoice_exists, is_approved_token, load_invoice, next_invoice_id, save_invoice,
    Invoice, InvoiceStatus, StorageKey,
};

#[contract]
pub struct InvoiceLiquidityContract;

#[contractimpl]
impl InvoiceLiquidityContract {

    // ----------------------------------------------------------------
    // initialize
    //
    // Called once by the deployer. Accepts a list of approved token
    // addresses (e.g. USDC SAC, EURC SAC, XLM SAC).
    // ----------------------------------------------------------------
    pub fn initialize(env: Env, tokens: Vec<Address>) -> Result<(), ContractError> {
        if env.storage().instance().has(&StorageKey::ApprovedTokens) {
            return Err(ContractError::Unauthorized); // already initialized
        }
        env.storage().instance().set(&StorageKey::ApprovedTokens, &tokens);
        Ok(())
    }

    // ----------------------------------------------------------------
    // submit_invoice
    //
    // Called by a freelancer to register an unpaid invoice.
    // The caller specifies which approved token the invoice is in.
    // ----------------------------------------------------------------
    pub fn submit_invoice(
        env:           Env,
        freelancer:    Address,
        payer:         Address,
        amount:        i128,
        due_date:      u64,
        discount_rate: u32,
        token:         Address,
    ) -> Result<u64, ContractError> {

        freelancer.require_auth();

        if amount <= 0 {
            return Err(ContractError::InvalidAmount);
        }

        if discount_rate == 0 || discount_rate > 5_000 {
            return Err(ContractError::InvalidDiscountRate);
        }

        let now = env.ledger().timestamp();
        if due_date <= now {
            return Err(ContractError::InvalidDueDate);
        }

        if !is_approved_token(&env, &token) {
            return Err(ContractError::UnapprovedToken);
        }

        let id = next_invoice_id(&env);

        let invoice = Invoice {
            id,
            freelancer,
            payer,
            amount,
            due_date,
            discount_rate,
            status:    InvoiceStatus::Pending,
            funder:    None,
            funded_at: None,
            token,
        };

        save_invoice(&env, &invoice);

        env.events().publish(
            (soroban_sdk::symbol_short!("submitted"),),
            id,
        );

        Ok(id)
    }

    // ----------------------------------------------------------------
    // fund_invoice
    //
    // LP funds a Pending invoice using the token specified on the invoice.
    // Supports XLM SAC — no manual wrapping required.
    // ----------------------------------------------------------------
    pub fn fund_invoice(
        env:        Env,
        funder:     Address,
        invoice_id: u64,
    ) -> Result<(), ContractError> {

        funder.require_auth();

        if !invoice_exists(&env, invoice_id) {
            return Err(ContractError::InvoiceNotFound);
        }

        let mut invoice = load_invoice(&env, invoice_id);

        match invoice.status {
            InvoiceStatus::Funded    => return Err(ContractError::AlreadyFunded),
            InvoiceStatus::Paid      => return Err(ContractError::AlreadyPaid),
            InvoiceStatus::Defaulted => return Err(ContractError::InvoiceDefaulted),
            InvoiceStatus::Pending   => {}
        }

        let discount_amount = invoice.amount
            .checked_mul(discount_rate_as_i128(invoice.discount_rate))
            .unwrap_or(0)
            / 10_000;

        let freelancer_payout = invoice.amount - discount_amount;

        let token = TokenClient::new(&env, &invoice.token);
        let contract_address = env.current_contract_address();

        token.transfer(&funder, &contract_address, &invoice.amount);
        token.transfer(&contract_address, &invoice.freelancer, &freelancer_payout);

        let now = env.ledger().timestamp();

        invoice.status    = InvoiceStatus::Funded;
        invoice.funder    = Some(funder.clone());
        invoice.funded_at = Some(now);

        save_invoice(&env, &invoice);

        env.events().publish(
            (soroban_sdk::symbol_short!("funded"),),
            invoice_id,
        );

        Ok(())
    }

    // ----------------------------------------------------------------
    // mark_paid
    //
    // Payer settles the invoice. Releases full amount + escrowed
    // discount to the LP using the invoice's token.
    // ----------------------------------------------------------------
    pub fn mark_paid(
        env:        Env,
        invoice_id: u64,
    ) -> Result<(), ContractError> {

        if !invoice_exists(&env, invoice_id) {
            return Err(ContractError::InvoiceNotFound);
        }

        let mut invoice = load_invoice(&env, invoice_id);

        invoice.payer.require_auth();

        match invoice.status {
            InvoiceStatus::Pending   => return Err(ContractError::NotFunded),
            InvoiceStatus::Paid      => return Err(ContractError::AlreadyPaid),
            InvoiceStatus::Defaulted => return Err(ContractError::InvoiceDefaulted),
            InvoiceStatus::Funded    => {}
        }

        let funder = invoice
            .funder
            .clone()
            .ok_or(ContractError::NotFunded)?;

        let token = TokenClient::new(&env, &invoice.token);
        let contract_address = env.current_contract_address();

        token.transfer(&invoice.payer, &contract_address, &invoice.amount);

        let discount_amount = invoice.amount
            .checked_mul(discount_rate_as_i128(invoice.discount_rate))
            .unwrap_or(0)
            / 10_000;

        token.transfer(&contract_address, &funder, &(invoice.amount + discount_amount));

        invoice.status = InvoiceStatus::Paid;
        save_invoice(&env, &invoice);

        env.events().publish(
            (soroban_sdk::symbol_short!("paid"),),
            invoice_id,
        );

        Ok(())
    }

    // ----------------------------------------------------------------
    // claim_yield — read-only, returns LP yield for a settled invoice
    // ----------------------------------------------------------------
    pub fn claim_yield(
        env:        Env,
        invoice_id: u64,
    ) -> Result<i128, ContractError> {

        if !invoice_exists(&env, invoice_id) {
            return Err(ContractError::InvoiceNotFound);
        }

        let invoice = load_invoice(&env, invoice_id);

        if let Some(ref funder) = invoice.funder {
            funder.require_auth();
        } else {
            return Err(ContractError::NothingToClaim);
        }

        match invoice.status {
            InvoiceStatus::Pending | InvoiceStatus::Funded => Ok(0),
            InvoiceStatus::Defaulted => Err(ContractError::InvoiceDefaulted),
            InvoiceStatus::Paid => {
                let yield_amount = invoice.amount
                    .checked_mul(discount_rate_as_i128(invoice.discount_rate))
                    .unwrap_or(0)
                    / 10_000;
                Ok(yield_amount)
            }
        }
    }

    // ----------------------------------------------------------------
    // get_invoice — read-only helper for frontends and tests
    // ----------------------------------------------------------------
    pub fn get_invoice(
        env:        Env,
        invoice_id: u64,
    ) -> Result<Invoice, ContractError> {
        if !invoice_exists(&env, invoice_id) {
            return Err(ContractError::InvoiceNotFound);
        }
        Ok(load_invoice(&env, invoice_id))
    }
}

// ----------------------------------------------------------------
// Private helpers
// ----------------------------------------------------------------

fn discount_rate_as_i128(rate: u32) -> i128 {
    rate as i128
}

mod test;
