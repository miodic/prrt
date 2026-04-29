mod traces;

pub(crate) use traces::Traces;

/// Thread-local low-overhead traces. Threads own the trace buffer and must return it when joining.
/// this implementation allocates a large buffer in memory, and allows appending records to it.
/// It drops new records once the buffer is full.
/// records must specify their type ´T´, and the buffer allocates sufficient memory for them.
///
/// AI Disclaimer: The tracing system (TracePoint, Traces) implementation was mostly generated with AI (Claude Sonnet 4.5)
/// and then manually revised and tested.
#[cfg(feature = "tracing")]
pub struct TracePoint<T> {
    buffer: Box<[T]>,
    position: usize,
}
#[cfg(feature = "tracing")]
impl<T> TracePoint<T> {
    #[inline]
    pub fn new(capacity: usize) -> Self
    where
        T: Default + Clone,
    {
        Self {
            buffer: vec![T::default(); capacity].into_boxed_slice(),
            position: 0,
        }
    }

    #[inline(always)]
    pub fn record(&mut self, value: T) {
        if self.position < self.buffer.len() {
            self.buffer[self.position] = value;
            self.position += 1;
        } else {
            //eprintln!("Trace buffer overflow.")
        }
    }

    #[inline]
    pub fn get(&self) -> &[T] {
        &self.buffer[..self.position]
    }
}

#[cfg(not(feature = "tracing"))]
pub struct TracePoint<T> {
    _marker: std::marker::PhantomData<T>,
}

#[cfg(not(feature = "tracing"))]
impl<T> TracePoint<T> {
    #[inline(always)]
    pub fn new(_capacity: usize) -> Self {
        Self {
            _marker: std::marker::PhantomData,
        }
    }

    #[inline(always)]
    pub fn record(&mut self, _value: T) {}

    #[inline(always)]
    pub fn get(&self) -> &[T] {
        &[]
    }
}

#[macro_export]
macro_rules! dump_trace {
    // Case 1: (u64, [T; N])
    ($path:expr, $data:expr, (u64, [$elem_ty:ty; $len:expr])) => {
        (move || -> Result<(), Box<dyn std::error::Error>> {
            #[derive(serde::Serialize)]
            struct Record<'a> {
                timestamp: &'a u64,
                value: String,
            }

            // Create compressed writer: File -> BufWriter -> Brotli -> CSV
            let file = ::std::fs::File::create($path)?;
            let buf = ::std::io::BufWriter::new(file);
            let brotli = ::brotli::CompressorWriter::new(buf, 4096, 8, 22);
            let mut wtr = ::csv::Writer::from_writer(brotli);

            for (timestamp, value) in $data {
                let value_str = format!("{:?}", &value[..]);
                wtr.serialize(Record {
                    timestamp,
                    value: value_str,
                })?;
            }
            wtr.flush()?;
            Ok(())
        })()
    };

    // Case 2: (u64, T)
    ($path:expr, $data:expr, (u64, $value_ty:ty)) => {
        (move || -> Result<(), Box<dyn std::error::Error>> {
            #[derive(serde::Serialize)]
            struct Record<'a, V> {
                timestamp: &'a u64,
                value: &'a V,
            }

            let file = ::std::fs::File::create($path)?;
            let buf = ::std::io::BufWriter::new(file);
            let brotli = ::brotli::CompressorWriter::new(buf, 4096, 8, 22);
            let mut wtr = ::csv::Writer::from_writer(brotli);

            for (timestamp, value) in $data {
                wtr.serialize(Record { timestamp, value })?;
            }
            wtr.flush()?;
            Ok(())
        })()
    };

    // Case 3: u64
    ($path:expr, $data:expr, u64) => {
        (move || -> Result<(), Box<dyn std::error::Error>> {
            let file = ::std::fs::File::create($path)?;
            let buf = ::std::io::BufWriter::new(file);
            let brotli = ::brotli::CompressorWriter::new(buf, 4096, 8, 22);
            let mut wtr = ::csv::Writer::from_writer(brotli);

            wtr.write_record(&["timestamp"])?;
            for &val in $data {
                wtr.serialize(val)?;
            }
            wtr.flush()?;
            Ok(())
        })()
    };

    // Case 4: generic
    ($path:expr, $data:expr, $type_tokens:tt) => {
        (move || -> Result<(), Box<dyn std::error::Error>> {
            let file = ::std::fs::File::create($path)?;
            let buf = ::std::io::BufWriter::new(file);
            let brotli = ::brotli::CompressorWriter::new(buf, 4096, 8, 22);
            let mut wtr = ::csv::Writer::from_writer(brotli);

            for row in $data {
                wtr.serialize(row)?;
            }
            wtr.flush()?;
            Ok(())
        })()
    };
}

#[macro_export]
macro_rules! impl_tracer {
    (
        $struct_name:ident {
             $($trace_name:ident : $trace_type:tt = $capacity:expr),+ $(,)?
        }
    ) => {
        use $crate::tracing::TracePoint;

        pub struct $struct_name {
            $(
                pub $trace_name: TracePoint<$trace_type>,
            )+
            pub thread_name: String,
        }

        impl $struct_name {
            #[inline]
            pub fn new(thread_name: impl Into<String>) -> Self {
                Self {
                    $(
                        $trace_name: TracePoint::new($capacity),
                    )+
                    thread_name: thread_name.into(),
                }
            }

            #[inline]
            pub fn new_default() -> Self {
                Self::new(
                    std::thread::current()
                        .name()
                        .unwrap_or("unnamed")
                )
            }

            pub fn dump_all(&self, base_path: &std::path::Path) {
                #[cfg(feature = "tracing")]
                {
                    if let Err(e) = std::fs::create_dir_all(base_path) {
                         eprintln!("Failed to create directory {:?}: {}", base_path, e);
                         return;
                    }

                    rayon::scope(|s| {
                        $(
                            s.spawn(|_| {
                                let file_name = format!("{}.csv.br", stringify!($trace_name));
                                let file_path = base_path.join(file_name);

                                if let Err(e) = $crate::dump_trace!(
                                    file_path.to_str().unwrap(),
                                    self.$trace_name.get(),
                                    $trace_type
                                ) {
                                    eprintln!("Failed to dump {}: {}", stringify!($trace_name), e);
                                }
                            });
                        )+
                    });
                }
                #[cfg(not(feature = "tracing"))]
                let _ = base_path;
            }
        }
    };
}
