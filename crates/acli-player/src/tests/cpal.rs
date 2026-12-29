//! Opening a cpal device, with one that only exists on paper.
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{
    Data, DeviceDescription, DeviceId, Error, ErrorKind, InputCallbackInfo, OutputCallbackInfo,
    SampleFormat, StreamConfig, StreamInstant, SupportedBufferSize, SupportedStreamConfig,
    SupportedStreamConfigRange,
};

use crate::device::open_on;
use crate::output::Controls;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Card {
    format: SampleFormat,
    /// Raised by the driver as soon as the stream is built.
    raises: Option<ErrorKind>,
    fails: Option<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Step {
    Config,
    Build,
    Play,
}

struct Running(bool);

impl StreamTrait for Running {
    fn play(&self) -> Result<(), Error> {
        if self.0 {
            return Err(Error::new(ErrorKind::DeviceBusy));
        }
        Ok(())
    }
    fn pause(&self) -> Result<(), Error> {
        Ok(())
    }
    fn buffer_size(&self) -> Result<cpal::FrameCount, Error> {
        Ok(0)
    }
    fn now(&self) -> StreamInstant {
        StreamInstant::ZERO
    }
}

impl fmt::Display for Card {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("card")
    }
}

fn no<T>() -> Result<T, Error> {
    Err(Error::new(ErrorKind::UnsupportedOperation))
}

impl DeviceTrait for Card {
    type SupportedInputConfigs = std::iter::Empty<SupportedStreamConfigRange>;
    type SupportedOutputConfigs = std::iter::Empty<SupportedStreamConfigRange>;
    type Stream = Running;

    fn description(&self) -> Result<DeviceDescription, Error> {
        no()
    }
    fn id(&self) -> Result<DeviceId, Error> {
        no()
    }
    fn supported_input_configs(&self) -> Result<Self::SupportedInputConfigs, Error> {
        no()
    }
    fn supported_output_configs(&self) -> Result<Self::SupportedOutputConfigs, Error> {
        no()
    }
    fn default_input_config(&self) -> Result<SupportedStreamConfig, Error> {
        no()
    }
    fn default_output_config(&self) -> Result<SupportedStreamConfig, Error> {
        if self.fails == Some(Step::Config) {
            return no();
        }
        Ok(SupportedStreamConfig::new(
            2,
            44100,
            SupportedBufferSize::Unknown,
            self.format,
        ))
    }
    fn build_input_stream_raw<D, E>(
        &self,
        _: StreamConfig,
        _: SampleFormat,
        _: D,
        _: E,
        _: Option<Duration>,
    ) -> Result<Running, Error>
    where
        D: FnMut(&Data, &InputCallbackInfo) + Send + 'static,
        E: FnMut(Error) + Send + 'static,
    {
        no()
    }
    fn build_output_stream_raw<D, E>(
        &self,
        _: StreamConfig,
        format: SampleFormat,
        _: D,
        mut error: E,
        _: Option<Duration>,
    ) -> Result<Running, Error>
    where
        D: FnMut(&mut Data, &OutputCallbackInfo) + Send + 'static,
        E: FnMut(Error) + Send + 'static,
    {
        assert_eq!(format, self.format, "built for another sample type");
        if self.fails == Some(Step::Build) {
            return no();
        }
        if let Some(kind) = self.raises {
            error(Error::new(kind));
        }
        Ok(Running(self.fails == Some(Step::Play)))
    }
}

fn card(format: SampleFormat) -> Card {
    Card {
        format,
        raises: None,
        fails: None,
    }
}

#[test]
fn every_supported_sample_format_opens_with_a_second_of_ring() {
    let controls = Arc::new(Controls::new(1.0));
    for format in [
        SampleFormat::F32,
        SampleFormat::F64,
        SampleFormat::I16,
        SampleFormat::U16,
        SampleFormat::I32,
    ] {
        let out = open_on(&card(format), &controls).expect("open");
        assert_eq!((out.rate, out.channels), (44100, 2));
        assert_eq!(out.ring.slots(), 88200);
        assert!(!out.dead.load(Ordering::SeqCst));
    }
}

#[test]
fn failures_to_open_are_reported() {
    let controls = Arc::new(Controls::new(1.0));
    let message = |card: Card| {
        open_on(&card, &controls)
            .err()
            .expect("an error")
            .to_string()
    };
    assert!(message(card(SampleFormat::U8)).starts_with("unsupported sample format"));
    for step in [Step::Config, Step::Build, Step::Play] {
        let broken = Card {
            fails: Some(step),
            ..card(SampleFormat::F32)
        };
        assert!(!message(broken).is_empty(), "{step:?}");
    }
}

#[test]
fn a_stream_is_condemned_only_by_errors_that_end_it() {
    let controls = Arc::new(Controls::new(1.0));
    for (kind, dead) in [
        (ErrorKind::Xrun, false),
        (ErrorKind::DeviceNotAvailable, true),
    ] {
        let raising = Card {
            raises: Some(kind),
            ..card(SampleFormat::F32)
        };
        let out = open_on(&raising, &controls).expect("open");
        assert_eq!(out.dead.load(Ordering::SeqCst), dead, "{kind:?}");
    }
}
