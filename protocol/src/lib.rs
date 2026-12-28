//! messages between the flight controller and the configurator, sent over usb serial.
//! each one is postcard encoded, then cobs framed so it ends in a zero byte
#![no_std]

use postcard::accumulator::{CobsAccumulator, FeedResult};
use serde::{Deserialize, Serialize};

/// once this is released, bump it whenever a message changes shape
pub const VERSION: u8 = 1;

/// largest encoded message, including framing
pub const MAX_FRAME: usize = 64;

/// Sent by the configurator
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToFc {
    /// ask who's there
    Hello,
    /// go into config mode, or stay in it. the board leaves if this stops coming
    Config,
    /// done, reboot into flight mode
    Reboot,
}

/// Sent by the flight controller
// INVARIANT: Hello stays first and starts with the version, so mismatched versions can still
// tell each other apart
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToHost<'a> {
    /// answer to [`ToFc::Hello`]
    Hello {
        msgv: u8,
        board: &'a str,
        firmware: &'a str,
    },
    /// answer to [`ToFc::Config`], we're in config mode
    Config,
    /// answer to [`ToFc::Config`], can't go into config mode right now. armed or still starting
    Busy,
}

/// Encodes a message into `buf`, none if it doesn't fit
pub fn encode<'b, T: Serialize>(msg: &T, buf: &'b mut [u8]) -> Option<&'b [u8]> {
    postcard::to_slice_cobs(msg, buf).ok().map(|b| &*b)
}

/// Bytes that didn't decode into a message
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadFrame;

/// Turns a stream of bytes back into messages
#[derive(Default)]
pub struct Decoder(CobsAccumulator<MAX_FRAME>);

impl Decoder {
    /// Takes bytes off the front of `input` and returns the next message, or none once it needs
    /// more bytes. Call it until it returns none, `input` can hold several messages
    ///
    /// ```
    /// use protocol::{Decoder, MAX_FRAME, ToFc, encode};
    ///
    /// let mut buf = [0; MAX_FRAME];
    /// let mut input = encode(&ToFc::Hello, &mut buf).unwrap();
    /// let mut decoder = Decoder::default();
    /// while let Some(msg) = decoder.decode(&mut input) {
    ///     assert_eq!(msg, Ok(ToFc::Hello));
    /// }
    /// ```
    pub fn decode<'a, T: Deserialize<'a>>(
        &'a mut self,
        input: &mut &[u8],
    ) -> Option<Result<T, BadFrame>> {
        let (msg, rest) = match self.0.feed_ref(input) {
            FeedResult::Consumed => (None, &[][..]),
            FeedResult::Success { data, remaining } => (Some(Ok(data)), remaining),
            FeedResult::DeserError(rest) | FeedResult::OverFull(rest) => {
                (Some(Err(BadFrame)), rest)
            }
        };
        *input = rest;
        msg
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIRST: ToHost = ToHost::Hello {
        msgv: VERSION,
        board: "libre_fc",
        firmware: "0.1.0",
    };
    const SECOND: ToHost = ToHost::Hello {
        msgv: 0,
        board: "mini_zero",
        firmware: "",
    };

    // both messages back to back, returns the length
    fn stream(out: &mut [u8]) -> usize {
        let first = encode(&FIRST, out).unwrap().len();
        first + encode(&SECOND, &mut out[first..]).unwrap().len()
    }

    #[test]
    fn decodes_any_chunk_size() {
        let mut buf = [0; 2 * MAX_FRAME];
        let len = stream(&mut buf);
        for size in 1..=len {
            let mut decoder = Decoder::default();
            let mut seen = 0;
            for mut chunk in buf[..len].chunks(size) {
                while let Some(msg) = decoder.decode(&mut chunk) {
                    assert_eq!(msg, Ok([FIRST, SECOND][seen]));
                    seen += 1;
                }
            }
            assert_eq!(seen, 2, "chunk size {size}");
        }
    }

    #[test]
    fn recovers_after_junk() {
        let mut buf = [0; 2 * MAX_FRAME];
        let len = stream(&mut buf);
        // nothing at all, some that fits in the buffer and some that doesn't
        for junk in [&[][..], &[7; 3], &[7; MAX_FRAME + 10]] {
            let mut decoder = Decoder::default();
            for mut input in [junk, &[0]] {
                while let Some(msg) = decoder.decode::<ToHost>(&mut input) {
                    assert_eq!(msg, Err(BadFrame));
                }
            }
            assert_eq!(decoder.decode(&mut &buf[..len]), Some(Ok(FIRST)));
        }
    }
}
