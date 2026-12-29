//! The receiver owns the review registration. At most one checked batch
//! can wait for the worker. Cancellation remains active while the reader
//! is blocked on the network or on the worker consuming earlier output.
use super::{Decoder, Result, denied};
use crate::orchestration::model_gateway::{
    access::Receipt,
    relay,
    review::{Challenge, Permit, Registration},
};
use axum::body::{Body, Bytes};
use futures::{Stream, StreamExt};
use std::{
    io,
    sync::{Arc, atomic::Ordering},
};
use tokio::sync::mpsc;

struct Batch {
    bytes: Bytes,
    terminal: Option<Receipt>,
}

async fn read(
    tx: &mpsc::Sender<Batch>,
    challenge: &Challenge,
    permit: &Permit,
    mut decoder: Decoder,
    receipt: Receipt,
    upstream: impl Stream<Item = std::result::Result<Bytes, reqwest::Error>>,
) -> Result<()> {
    futures::pin_mut!(upstream);
    while let Some(chunk) = upstream.next().await {
        let chunk = chunk.map_err(|_| denied())?;
        let bytes = decoder.push(&chunk, &challenge.state.manifest.model, &permit.key)?;
        if !bytes.is_empty() {
            tx.send(Batch {
                bytes: bytes.into(),
                terminal: None,
            })
            .await
            .map_err(|_| denied())?;
        }
    }
    let (bytes, usage) = decoder.finish_with_usage()?;
    let mut receipt = receipt;
    receipt.attach(usage)?;
    tx.send(Batch {
        bytes: bytes.into(),
        terminal: Some(receipt),
    })
    .await
    .map_err(|_| denied())
}

async fn release(
    challenge: &Arc<Challenge>,
    permit: &Arc<Permit>,
    receipt: Option<Receipt>,
) -> Result<()> {
    let request = challenge.clone();
    let consent = permit.clone();
    tokio::task::spawn_blocking(move || {
        relay::current(&request, Some(&consent))?;
        if let Some(mut receipt) = receipt {
            receipt.finalize("confirmed")?;
            relay::current(&request, Some(&consent))?;
        }
        Ok(())
    })
    .await
    .map_err(|_| denied())?
}

fn stopped() -> io::Error {
    io::Error::other("incomplete model stream")
}

pub(in crate::orchestration::model_gateway) fn outgoing(
    registration: Registration,
    permit: Arc<Permit>,
    receipt: Receipt,
    upstream: impl Stream<Item = std::result::Result<Bytes, reqwest::Error>> + Send + 'static,
) -> Result<Body> {
    let challenge = registration.challenge.clone();
    let parser = Decoder::new(
        challenge.state.manifest.responses(),
        &challenge.request.body,
    )?;
    let consent = permit.clone();
    let (tx, mut rx) = mpsc::channel::<Batch>(1);
    tokio::spawn(async move {
        tokio::select! {
            biased;
            _=tx.closed()=>{},
            _=relay::revoked(&challenge,Some(&consent))=>{},
            _=read(&tx,&challenge,&consent,parser,receipt,upstream)=>{},
        }
        // Dropping the sender without a terminal batch is always an
        // unsuccessful body. Receipt drop retains unknown effects.
    });
    let stream = async_stream::stream! {
        let owner=registration;
        let mut total=0u64;
        loop{
            let Some(mut packet)=rx.recv().await else{
                yield Err(stopped());
                break;
            };
            let last=packet.terminal.is_some();
            if release(&owner.challenge,&permit,packet.terminal.take()).await.is_err()
                || owner.challenge.abort.is_cancelled() || owner.challenge.state.stop.is_cancelled() {
                yield Err(stopped());
                break;
            }
            total+=packet.bytes.len() as u64;
            owner.challenge.stream_bytes.store(total,Ordering::Release);
            yield Ok(packet.bytes);
            if last{break;}
        }
    };
    Ok(Body::from_stream(stream))
}
