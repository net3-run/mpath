mod ack;
mod data;
mod dgram;
mod rtx;

pub(crate) use data::flush_data;
pub(crate) use dgram::flush_dgram;
pub(crate) use rtx::{collect_deadline_reinject, collect_pto, flush_rtx};

/// Maximum packets emitted by one flush pass.
pub(super) const TX_PKT_MAX: usize = 256;
/// Extra control retransmissions allowed past the congestion window per burst.
pub(crate) const RTX_CTL_ESCAPE_MAX: usize = 2;
/// Extra data retransmissions allowed past the congestion window per burst.
pub(crate) const RTX_DATA_ESCAPE_MAX: usize = 1;
