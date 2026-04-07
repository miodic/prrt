use pyo3::exceptions::{PyRuntimeError, PyTimeoutError};
use pyo3::prelude::*;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use prrt::{ReceiveError, Sock};


/* If you want to use the lltc wrapper, remember to uncomment `m.add_class::<PyTcScheduler>()?;` below!

use lltc::{DelayConfig, LossConfig, LossKind, NetworkConfig, NetworkConfigurationScheduler};
#[pyclass]
struct PyTcScheduler {
    inner: NetworkConfigurationScheduler,
}

#[pymethods]
impl PyTcScheduler {
    #[new]
    fn new() -> Self {
        PyTcScheduler {
            inner: NetworkConfigurationScheduler::new(),
        }
    }

    fn queue_gilbert_elliot(
        &mut self,
        p: f64,
        r: f64,
        delay_ms: u64,
        sender_port: u16,
        receiver_port: u16,
    ) {
        let p = p as f32;
        let r = r as f32;
        let config = NetworkConfig {
            device: "lo".to_string(),
            sender_port: Some(sender_port),
            receiver_port: Some(receiver_port),
            delay: DelayConfig {
                time: Duration::from_millis(delay_ms),
                ..Default::default()
            },
            loss: LossConfig {
                kind: LossKind::GilbertElliot {
                    p,
                    r,
                    h: 0.0,
                    k: 1.0,
                },
                ..Default::default()
            },
        };
        self.inner.queue(config);
    }

    fn apply_next(&mut self) -> PyResult<()> {
        self.inner
            .apply_next()
            .map_err(|e| PyRuntimeError::new_err(format!("tc error: {:?}", e)))?;
        Ok(())
    }
}
*/

#[pyclass(name = "Sock")]
struct PySock {
    // Wrapped in Arc<Mutex> to provide Send + Sync guarantees to PyO3, due to GIL shenanigans.
    inner: Arc<Mutex<Option<Sock>>>,
}

#[pymethods]
impl PySock {
    #[staticmethod]
    fn new_sender(py: Python<'_>, local_addr: &str, remote_addr: &str, plr: f64, delay_ms: u64) -> PyResult<Self> {
        let local = local_addr
            .parse()
            .map_err(|e| PyRuntimeError::new_err(format!("Invalid local_addr: {}", e)))?;
        let remote = remote_addr
            .parse()
            .map_err(|e| PyRuntimeError::new_err(format!("Invalid remote_addr: {}", e)))?;
        
        // Release the GIL while the underlying socket initializes
        let sock = py.detach(move || {
            Sock::new_sender(local, remote, plr, Duration::from_millis(delay_ms))
        }).map_err(|e| PyRuntimeError::new_err(format!("Init sender failed: {}", e)))?;
            
        Ok(PySock { inner: Arc::new(Mutex::new(Some(sock))) })
    }

    #[staticmethod]
    fn new_receiver(py: Python<'_>, local_addr: &str, remote_addr: &str) -> PyResult<Self> {
        let local = local_addr
            .parse()
            .map_err(|e| PyRuntimeError::new_err(format!("Invalid local_addr: {}", e)))?;
        let remote = remote_addr
            .parse()
            .map_err(|e| PyRuntimeError::new_err(format!("Invalid remote_addr: {}", e)))?;
            
        // Release the GIL while the underlying socket initializes
        let sock = py.detach(move || {
            Sock::new_receiver(local, remote)
        }).map_err(|e| PyRuntimeError::new_err(format!("Init receiver failed: {}", e)))?;
            
        Ok(PySock { inner: Arc::new(Mutex::new(Some(sock))) })
    }

    fn update_constraints(&mut self, plr: f64, delay_ms: u64) -> PyResult<()> {
        let mut guard = self.inner.lock().unwrap();
        if let Some(sock) = guard.as_mut() {
            sock.update_constraints(plr, Duration::from_millis(delay_ms));
            Ok(())
        } else {
            Err(PyRuntimeError::new_err("Socket is closed"))
        }
    }

    fn send(&mut self, bytes: &[u8]) -> PyResult<()> {
        let mut guard = self.inner.lock().unwrap();
        if let Some(sock) = guard.as_mut() {
            sock.send(bytes.to_vec());
            Ok(())
        } else {
            Err(PyRuntimeError::new_err("Socket is closed"))
        }
    }

    fn receive_with_timeout(&self, py: Python<'_>, timeout_ms: u64) -> PyResult<Vec<u8>> {
        let inner = self.inner.clone();
        let timeout = Duration::from_millis(timeout_ms);
        
        let res: Result<Result<Vec<u8>, ReceiveError>, &'static str> = py.detach(move || {
            let mut guard = inner.lock().unwrap();
            let sock = guard.as_mut().ok_or("Socket is closed")?;
            Ok(sock.receive_with_timeout(timeout))
        });
        
        match res {
            Ok(Ok(data)) => Ok(data),
            Ok(Err(ReceiveError::Timeout)) => Err(PyTimeoutError::new_err("Receive timeout")),
            Ok(Err(ReceiveError::Terminated)) => Err(PyRuntimeError::new_err("Terminated")),
            Err(_) => Err(PyRuntimeError::new_err("Socket is closed")),
        }
    }

    fn close(&mut self) -> PyResult<()> {
        let mut guard = self.inner.lock().unwrap();
        if let Some(sock) = guard.take() {
            sock.close();
            Ok(())
        } else {
            Err(PyRuntimeError::new_err("Socket is already closed"))
        }
    }
}

#[pymodule]
fn prrt_py(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<PySock>()?;
    // m.add_class::<PyTcScheduler>()?;
    Ok(())
}