use std::collections::{BTreeMap, VecDeque};

use futures_util::{StreamExt as _, future::BoxFuture, stream::FuturesUnordered};

use crate::models::{FrpcLogDetail, FrpcLogEvent, ProbeTcp};
use crate::probe::test_local_tcp;

const CONCURRENT_CHECKS: usize = 8;

pub(super) struct Diagnosis {
    pub(super) tunnel_id: i64,
    pub(super) event: FrpcLogEvent,
    pub(super) target: Option<(String, u16)>,
}

impl Diagnosis {
    fn complete(mut self, result: ProbeTcp) -> (i64, FrpcLogEvent) {
        if let Some(FrpcLogDetail::Diagnosis { local_tcp, .. }) = &mut self.event.detail {
            *local_tcp = result;
        }
        if result == ProbeTcp::Failed && self.event.level == "INFO" {
            self.event.level = "WARN".into();
        }
        self.event.message.push_str(match result {
            ProbeTcp::Passed => " · Local TCP reachable",
            ProbeTcp::Failed => " · Local TCP unreachable",
            ProbeTcp::Skipped => " · Local TCP not tested",
        });
        (self.tunnel_id, self.event)
    }
}

#[derive(Default)]
pub(super) struct DiagnosisChecks {
    queued: VecDeque<Diagnosis>,
    active: BTreeMap<u64, Diagnosis>,
    probes: FuturesUnordered<BoxFuture<'static, (u64, ProbeTcp)>>,
    next_id: u64,
}

impl DiagnosisChecks {
    pub(super) fn extend(&mut self, diagnoses: Vec<Diagnosis>) {
        self.queued.extend(diagnoses);
    }

    pub(super) fn is_empty(&self) -> bool {
        self.queued.is_empty() && self.active.is_empty()
    }

    pub(super) async fn next(&mut self) -> Option<(i64, FrpcLogEvent)> {
        while self.active.len() < CONCURRENT_CHECKS {
            let Some(mut diagnosis) = self.queued.pop_front() else {
                break;
            };
            let Some((host, port)) = diagnosis.target.take() else {
                return Some(diagnosis.complete(ProbeTcp::Skipped));
            };
            let id = self.next_id;
            self.next_id += 1;
            self.active.insert(id, diagnosis);
            self.probes.push(Box::pin(
                async move { (id, test_local_tcp(&host, port).await) },
            ));
        }
        let (id, result) = self.probes.next().await?;
        self.active
            .remove(&id)
            .map(|diagnosis| diagnosis.complete(result))
    }

    pub(super) fn finish(self) -> impl Iterator<Item = (i64, FrpcLogEvent)> {
        self.active
            .into_values()
            .chain(self.queued)
            .map(|diagnosis| diagnosis.complete(ProbeTcp::Skipped))
    }
}
