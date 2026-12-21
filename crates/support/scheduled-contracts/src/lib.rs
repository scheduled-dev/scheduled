//! Scheduled v1 wire types.

pub mod failure;
pub mod gateway;

#[cfg(feature = "protobuf")]
pub mod v1 {
    include!(concat!(env!("OUT_DIR"), "/scheduled.v1.rs"));
}
