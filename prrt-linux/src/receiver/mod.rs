pub(crate) mod common;

#[cfg(all(not(feature = "dtls"), not(feature = "io_uring")))]
mod driver_udp;
#[cfg(all(not(feature = "dtls"), not(feature = "io_uring")))]
pub use driver_udp::ReceiverDriver as ReceiverRunner;

#[cfg(feature = "io_uring")]
mod driver_uring;
#[cfg(feature = "io_uring")]
pub use driver_uring::ReceiverDriver as ReceiverRunner;

#[cfg(feature = "dtls")]
mod driver_dtls;
#[cfg(feature = "dtls")]
pub use driver_dtls::ReceiverDriver as ReceiverRunner;