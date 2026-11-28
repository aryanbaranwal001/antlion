use serde_json::{Value, json};
use soroban_env_host::fees::{
    FeeConfiguration, LedgerEntryRentChange, RentFeeConfiguration, RentWriteFeeConfiguration,
    compute_rent_fee, compute_rent_write_fee_per_1kb, compute_transaction_resource_fee,
};

pub use soroban_env_host::fees::TransactionResources;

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

/// What the network would charge for `tx` with the rent `changes`, at `ledger`.
pub fn fee(tx: &TransactionResources, changes: &[LedgerEntryRentChange], ledger: u32) -> Fee {
    let (resources, events) = compute_transaction_resource_fee(tx, &CONFIG);
    let rent = RentFeeConfiguration {
        fee_per_write_1kb: CONFIG.fee_per_write_1kb,
        fee_per_rent_1kb: compute_rent_write_fee_per_1kb(STATE_SIZE, &RENT_WRITE),
        fee_per_write_entry: CONFIG.fee_per_write_entry,
        persistent_rent_rate_denominator: PERSISTENT_RENT_RATE_DENOMINATOR,
        temporary_rent_rate_denominator: TEMPORARY_RENT_RATE_DENOMINATOR,
    };
    Fee {
        resources,
        events,
        rent: compute_rent_fee(changes, &rent, ledger),
    }
}
