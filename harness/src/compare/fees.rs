use serde_json::{Value, json};
use soroban_env_host::fees::{
    FeeConfiguration, LedgerEntryRentChange, RentFeeConfiguration, RentWriteFeeConfiguration,
    compute_rent_fee, compute_rent_write_fee_per_1kb, compute_transaction_resource_fee,
};
use soroban_env_host::{
    HostError,
    budget::Budget,
    e2e_invoke,
    xdr::{LedgerKey, Limits, WriteXdr},
};

pub use soroban_env_host::fees::TransactionResources;

use super::call::{Setup, deploy};

/// The ledger the mainnet fee settings below were read at, with `stellar network settings`.
pub const LEDGER: u32 = 65_737_960;

/// The mainnet fee settings at `LEDGER`, in stroops.
const CONFIG: FeeConfiguration = FeeConfiguration {
    fee_per_instruction_increment: 3,
    fee_per_disk_read_entry: 781,
    fee_per_write_entry: 1250,
    fee_per_disk_read_1kb: 223,
    fee_per_write_1kb: 437,
    fee_per_historical_1kb: 2029,
    fee_per_contract_event_1kb: 2500,
    fee_per_transaction_size_1kb: 203,
};

const RENT_WRITE: RentWriteFeeConfiguration = RentWriteFeeConfiguration {
    state_target_size_bytes: 3_000_000_000,
    rent_fee_1kb_state_size_low: -17_000,
    rent_fee_1kb_state_size_high: 10_000,
    state_size_rent_fee_growth_factor: 5000,
};

/// The mean size of the live Soroban state over the window that ends at `LEDGER`, in bytes.
const STATE_SIZE: i64 = 1_699_406_743;

/// The fewest ledgers a new persistent entry, such as a contract's code, lives on mainnet.
pub const MIN_PERSISTENT_TTL: u32 = 2_073_600;

const PERSISTENT_RENT_RATE_DENOMINATOR: i64 = 1215;
const TEMPORARY_RENT_RATE_DENOMINATOR: i64 = 2430;

/// The resource fee of one transaction, in stroops, split as the network splits it.
pub struct Fee {
    /// CPU, entries and bytes read and written, the transaction size and its history.
    pub resources: i64,
    /// The contract events, which the network refunds when unused.
    pub events: i64,
    /// The rent of the entries the call created, grew or extended.
    pub rent: i64,
}

impl Fee {
    pub fn total(&self) -> i64 {
        self.resources + self.events + self.rent
    }

    pub fn json(&self) -> Value {
        json!({
            "total": self.total(),
            "resources": self.resources,
            "events": self.events,
            "rent": self.rent,
        })
    }
}

fn rent_config() -> RentFeeConfiguration {
    RentFeeConfiguration {
        fee_per_write_1kb: CONFIG.fee_per_write_1kb,
        fee_per_rent_1kb: compute_rent_write_fee_per_1kb(STATE_SIZE, &RENT_WRITE),
        fee_per_write_entry: CONFIG.fee_per_write_entry,
        persistent_rent_rate_denominator: PERSISTENT_RENT_RATE_DENOMINATOR,
        temporary_rent_rate_denominator: TEMPORARY_RENT_RATE_DENOMINATOR,
    }
}

/// What the network would charge for `tx` with the rent `changes`, at `ledger`.
pub fn fee(tx: &TransactionResources, changes: &[LedgerEntryRentChange], ledger: u32) -> Fee {
    let (resources, events) = compute_transaction_resource_fee(tx, &CONFIG);
    Fee {
        resources,
        events,
        rent: compute_rent_fee(changes, &rent_config(), ledger),
    }
}

/// The rent, in stroops, of `wasm`'s code entry for the `MIN_PERSISTENT_TTL` ledgers a
/// new one lives on mainnet. The entry's size for rent is its XDR plus the memory the
/// host charges for the parsed module.
pub fn code_rent(wasm: &[u8]) -> Result<i64, HostError> {
    let setup = Setup {
        cached: false,
        authed: false,
    };
    let (host, _) = deploy(wasm, setup)?;
    let budget = Budget::default();
    let mut size = 0;
    for (k, e) in host.get_stored_entries()? {
        if let (LedgerKey::ContractCode(_), Some((e, _))) = (k.as_ref(), e) {
            let xdr = e.to_xdr(Limits::none())?;
            size = e2e_invoke::entry_size_for_rent(&budget, &e, xdr.len() as u32)?;
        }
    }
    let change = LedgerEntryRentChange {
        is_persistent: true,
        is_code_entry: true,
        old_size_bytes: 0,
        new_size_bytes: size,
        old_live_until_ledger: 0,
        new_live_until_ledger: MIN_PERSISTENT_TTL,
    };
    Ok(compute_rent_fee(&[change], &rent_config(), 1))
}
