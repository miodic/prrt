mod traces;
pub(crate) use traces::Traces;

pub struct TracePoint<T> {
    buffer: Box<[T]>,
    position: usize,
}

impl<T: Copy> TracePoint<T> {
    #[inline]
    pub fn new(capacity: usize) -> Self
    where
        T: Default,
    {
        Self {
            buffer: vec![T::default(); capacity].into_boxed_slice(),
            position: 0,
        }
    }

    /// record a new value
    ///
    /// This will silently drop if the buffer is at capacity
    #[inline(always)]
    pub fn record(&mut self, value: T) {
        if self.position < self.buffer.len() {
            self.buffer[self.position] = value;
            self.position += 1;
        } else {
            // eprintln!("Trace buffer overflow.")
        }
    }

    #[inline]
    pub fn get(&self) -> &[T] {
        &self.buffer[..self.position]
    }
}

#[macro_export]
macro_rules! impl_tracer {
    (
        $struct_name:ident {
            $(
                $trace_name:ident : $trace_type:ty = $capacity:expr
            ),+ $(,)?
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
        }
    };
}
