use tokio::task::JoinHandle;

/// Sample the original listener's task once for both enabled and address.
/// An inactive task retained by the lifecycle owner no longer owns a port.
pub(super) fn active_address<'a>(address: &'a str, task: &JoinHandle<()>) -> Option<&'a str> {
    (!task.is_finished()).then_some(address)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{net::TcpListener, sync::oneshot};

    #[tokio::test]
    async fn a_real_loopback_listener_does_not_advertise_a_released_port() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(addr.ip().is_loopback() && addr.port() != 0);
        let advertised = format!("http://{addr}");
        let (stop, stopped) = oneshot::channel::<()>();
        let mut task = tokio::spawn(async move {
            let _ = stopped.await;
            drop(listener);
        });
        assert_eq!(
            active_address(&advertised, &task),
            Some(advertised.as_str())
        );
        assert!(TcpListener::bind(addr).await.is_err());
        stop.send(()).unwrap();
        (&mut task).await.unwrap();
        assert_eq!(active_address(&advertised, &task), None);
        assert_eq!(
            TcpListener::bind(addr).await.unwrap().local_addr().unwrap(),
            addr
        );
    }
}
