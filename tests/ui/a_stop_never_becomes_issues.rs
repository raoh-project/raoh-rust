use raoh::{DecodeError, Issues, Stopped};

fn from_a_decode(error: DecodeError) -> Issues {
    error.into()
}

fn from_a_stop(stop: Stopped) -> Issues {
    stop.into()
}

fn main() {}
