use getrandom::fill as rand_fill;
use log::debug;
use mpath_compio::MpShardHandle;

use crate::{
  Error, Result,
  auth::{AuthSession, SyncAuth},
  engine::{SyncConfig, common::TransferCtx},
  model::SubspaceId,
  proto::{PROTO_VERSION, SyncFrame},
  space::SyncScope,
};

pub(crate) async fn server_handshake<A: SyncAuth>(
  ctx: &mut TransferCtx,
  handle: &MpShardHandle,
  ctrl_tx: u32,
  cfg: &SyncConfig,
  auth: &A,
  local_subspace: SubspaceId,
) -> Result<(AuthSession, SyncScope)> {
  debug!("server: sending AuthChallenge");
  let mut server_nonce = [0u8; 32];
  rand_fill(&mut server_nonce)?;
  ctx
    .send_frame(
      handle,
      ctrl_tx,
      &SyncFrame::AuthChallenge {
        version: PROTO_VERSION,
        subspace: local_subspace,
        nonce: server_nonce,
      },
    )
    .await?;

  loop {
    let frame_li = ctx.recv_frame_batch(handle, cfg.io_timeout).await?;
    for (_, frame) in frame_li {
      if let SyncFrame::HandshakeReq {
        version,
        subspace,
        client_nonce,
        proof,
        scope_prefix,
        ..
      } = frame
      {
        if version != PROTO_VERSION {
          let _ = ctx
            .send_frame(
              handle,
              ctrl_tx,
              &SyncFrame::HandshakeAck {
                accepted: false,
                server_subspace: local_subspace,
                server_proof: Vec::new(),
                seed_policy: cfg.seed_policy,
                reason: format!("unsupported version {version}"),
              },
            )
            .await;
          return Err(Error::Version(version));
        }
        let session = match auth.verify_peer(&server_nonce, subspace, &proof) {
          Ok(s) => s,
          Err(err) => {
            let _ = ctx
              .send_frame(
                handle,
                ctrl_tx,
                &SyncFrame::HandshakeAck {
                  accepted: false,
                  server_subspace: local_subspace,
                  server_proof: Vec::new(),
                  seed_policy: cfg.seed_policy,
                  reason: err.to_string(),
                },
              )
              .await;
            return Err(err);
          }
        };
        let server_proof = auth.make_hello_proof(&client_nonce)?;
        ctx
          .send_frame(
            handle,
            ctrl_tx,
            &SyncFrame::HandshakeAck {
              accepted: true,
              server_subspace: local_subspace,
              server_proof,
              seed_policy: cfg.seed_policy,
              reason: String::new(),
            },
          )
          .await?;
        let eff_prefix = match &cfg.subdir {
          Some(srv_sub) if srv_sub.is_prefix_of(&scope_prefix) => scope_prefix,
          Some(srv_sub) => srv_sub.clone(),
          None => scope_prefix,
        };
        return Ok((session, SyncScope::for_prefix(eff_prefix, None)));
      }
    }
  }
}
