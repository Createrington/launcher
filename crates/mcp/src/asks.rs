use std::{
    sync::{
        atomic::{AtomicU32, Ordering},
        Mutex, PoisonError,
    },
    time::Duration,
};

use serde::Serialize;
use tokio::{sync::oneshot, time::timeout};

use crate::{
    change::ChangeShown,
    permission::{Asking, Player, ToolArea, Verdict},
};

/// How long a question waits in the window before the AI client is told the player did not answer.
pub(crate) const PLAYER_ANSWERS_WITHIN: Duration = Duration::from_secs(300);

/// A question of an AI client that waits for the player in the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "bindings", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "camelCase")]
pub struct ClientAsk {
    pub id: u32,
    pub area: ToolArea,
    /// What the call would change, for a call that changes something.
    pub change: Option<ChangeShown>,
    /// The name of the instance whose game the call would start, for a call that starts one.
    pub starts: Option<String>,
}

struct Waiting {
    ask: ClientAsk,
    answer: oneshot::Sender<bool>,
}

type Told = Box<dyn Fn(&[ClientAsk]) + Send + Sync>;

/// The questions AI clients have for the player. Whoever shows them hears the ones that wait each time they change.
pub struct Asks {
    waiting: Mutex<Vec<Waiting>>,
    next: AtomicU32,
    within: Duration,
    told: Told,
}

impl Asks {
    pub fn new(told: impl Fn(&[ClientAsk]) + Send + Sync + 'static) -> Self {
        Self::answered_within(PLAYER_ANSWERS_WITHIN, told)
    }

    fn answered_within(
        within: Duration,
        told: impl Fn(&[ClientAsk]) + Send + Sync + 'static,
    ) -> Self {
        Self {
            waiting: Mutex::new(Vec::new()),
            next: AtomicU32::new(1),
            within,
            told: Box::new(told),
        }
    }

    /// The questions that wait, the oldest first.
    pub fn waiting(&self) -> Vec<ClientAsk> {
        asks_of(&self.locked())
    }

    /// The player's answer to the question `id`. A question that no longer waits is passed over.
    pub fn answer(&self, id: u32, allowed: bool) {
        if let Some(waiting) = self.taken(id) {
            // The asker may have left in this moment: then nobody hears the answer and nothing is done.
            let _ = waiting.answer.send(allowed);
        }
    }

    fn taken(&self, id: u32) -> Option<Waiting> {
        let (taken, left) = {
            let mut waiting = self.locked();
            let at = waiting.iter().position(|waiting| waiting.ask.id == id)?;
            (waiting.remove(at), asks_of(&waiting))
        };
        (self.told)(&left);
        Some(taken)
    }

    fn locked(&self) -> std::sync::MutexGuard<'_, Vec<Waiting>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn asks_of(waiting: &[Waiting]) -> Vec<ClientAsk> {
    waiting.iter().map(|waiting| waiting.ask.clone()).collect()
}

struct TakenBack<'a> {
    asks: &'a Asks,
    id: u32,
}

impl Drop for TakenBack<'_> {
    fn drop(&mut self) {
        self.asks.taken(self.id);
    }
}

impl Player for Asks {
    async fn asked(&self, asking: Asking) -> Verdict {
        let (answer, answered) = oneshot::channel();
        let ask = ClientAsk {
            id: self.next.fetch_add(1, Ordering::Relaxed),
            area: asking.area,
            change: asking.change,
            starts: asking.starts,
        };
        // Dropped with this future: a question whose asker left, or that waited its time out, leaves the window.
        let _taken_back = TakenBack {
            asks: self,
            id: ask.id,
        };
        let now = {
            let mut waiting = self.locked();
            waiting.push(Waiting { ask, answer });
            asks_of(&waiting)
        };
        (self.told)(&now);
        match timeout(self.within, answered).await {
            Ok(Ok(true)) => Verdict::Allowed,
            Ok(Ok(false)) => Verdict::Declined,
            Ok(Err(_)) | Err(_) => Verdict::Unanswered,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{mpsc, Arc};

    use super::*;

    fn heard() -> (Arc<Asks>, mpsc::Receiver<Vec<ClientAsk>>) {
        heard_within(PLAYER_ANSWERS_WITHIN)
    }

    fn heard_within(within: Duration) -> (Arc<Asks>, mpsc::Receiver<Vec<ClientAsk>>) {
        let (told, heard) = mpsc::channel();
        let asks = Asks::answered_within(within, move |waiting| {
            told.send(waiting.to_vec()).unwrap();
        });
        (Arc::new(asks), heard)
    }

    async fn asking(asks: &Arc<Asks>) -> tokio::task::JoinHandle<Verdict> {
        let asks = Arc::clone(asks);
        let asking = tokio::spawn(async move { asks.asked(Asking::about(ToolArea::Logs)).await });
        tokio::task::yield_now().await;
        asking
    }

    #[tokio::test]
    async fn a_question_waits_in_the_window_until_the_player_answers_it() {
        let (asks, heard) = heard();

        let first = asking(&asks).await;
        let second = asking(&asks).await;
        let waiting = asks.waiting();
        assert_eq!(waiting.len(), 2);
        assert_eq!(waiting[0].area, ToolArea::Logs);
        assert_ne!(waiting[0].id, waiting[1].id);
        assert_eq!(heard.try_iter().last().unwrap(), waiting);

        asks.answer(waiting[1].id, false);
        assert_eq!(second.await.unwrap(), Verdict::Declined);
        assert_eq!(asks.waiting(), waiting[..1]);
        assert_eq!(heard.try_iter().last().unwrap(), waiting[..1]);

        asks.answer(waiting[0].id, true);
        assert_eq!(first.await.unwrap(), Verdict::Allowed);
        assert_eq!(heard.try_iter().last().unwrap(), []);
    }

    #[tokio::test]
    async fn an_answer_to_a_question_that_no_longer_waits_is_passed_over() {
        let (asks, heard) = heard();
        let asked = asking(&asks).await;
        let id = asks.waiting()[0].id;
        asks.answer(id, true);
        assert_eq!(asked.await.unwrap(), Verdict::Allowed);
        let told = heard.try_iter().count();

        asks.answer(id, false);
        asks.answer(id + 7, true);

        assert_eq!(heard.try_iter().count(), 0, "after {told} tellings");
    }

    #[tokio::test]
    async fn a_question_whose_asker_left_leaves_the_window() {
        let (asks, heard) = heard();
        let asked = asking(&asks).await;
        assert_eq!(asks.waiting().len(), 1);

        asked.abort();
        assert!(asked.await.unwrap_err().is_cancelled());

        assert_eq!(asks.waiting(), []);
        assert_eq!(heard.try_iter().last().unwrap(), []);
    }

    #[tokio::test]
    async fn a_question_nobody_answers_in_time_is_unanswered_and_leaves_the_window() {
        let (asks, heard) = heard_within(Duration::from_millis(20));

        let asked = asks.asked(Asking::about(ToolArea::Logs)).await;
        assert_eq!(asked, Verdict::Unanswered);

        assert_eq!(asks.waiting(), []);
        assert_eq!(heard.try_iter().last().unwrap(), []);
    }
}
