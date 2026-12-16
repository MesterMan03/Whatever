//! A performance owns a topologically ordered graph. Only ready work is
//! dispatched. Each musician constructs and drops its own thread-local state.
use std::{
    collections::{BinaryHeap, VecDeque},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub type Outcome<R> = Result<Arc<R>, String>;

#[derive(Clone, Default)]
pub struct Cancellation(Arc<AtomicBool>);
impl Cancellation {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

pub struct Job<T> {
    pub work: T,
    pub after: Vec<usize>,
    pub cancel: Cancellation,
    /// Expected relative cost, used to put the longest remaining path first.
    pub cost: u32,
}
impl<T> Job<T> {
    pub fn new(work: T, after: Vec<usize>) -> Self {
        Self {
            work,
            after,
            cancel: Cancellation::default(),
            cost: 1,
        }
    }
}
pub struct Report<R> {
    pub results: Vec<Outcome<R>>,
    pub elapsed: Duration,
    pub busy: Duration,
    pub peak: usize,
    pub timings: Vec<Duration>,
    pub starts: Vec<Duration>,
    pub lanes: Vec<Option<usize>>,
}
pub struct Performance<R> {
    pub cancel: Cancellation,
    pub finished: Receiver<Report<R>>,
}
struct Graph<T, R> {
    jobs: Vec<Option<Job<T>>>,
    outputs: Vec<Option<Outcome<R>>>,
    next: Vec<Vec<usize>>,
    remaining: Vec<usize>,
    depth: Vec<u64>,
    ready: BinaryHeap<(u64, std::cmp::Reverse<usize>)>,
    stop: Cancellation,
    done: Sender<Report<R>>,
    started: Instant,
    left: usize,
    turn: Instant,
    latency: Duration,
    starts: Vec<Duration>,
    lanes: Vec<Option<usize>>,
    timings: Vec<Duration>,
}

struct Task<T, R> {
    graph: usize,
    node: usize,
    work: T,
    inputs: Vec<Arc<R>>,
    stop: Cancellation,
    cancel: Cancellation,
}
enum Signal<T, R> {
    Submit(Box<Graph<T, R>>),
    Done(usize, usize, usize, Outcome<R>, Instant, Duration),
    Shutdown,
}

impl<T, R> Graph<T, R> {
    fn build(
        jobs: Vec<Job<T>>,
        stop: Cancellation,
        done: Sender<Report<R>>,
    ) -> Result<Self, String> {
        let n = jobs.len();
        if n == 0 {
            return Err("empty score".into());
        }
        let mut next = vec![Vec::new(); n];
        let mut remaining = Vec::with_capacity(n);
        let mut depth = vec![0u64; n];
        let mut ready = BinaryHeap::new();
        for (i, node) in jobs.iter().enumerate() {
            remaining.push(node.after.len());
            for &dep in &node.after {
                if dep >= i {
                    return Err("dependencies must refer to preceding jobs".into());
                }
                next[dep].push(i);
            }
        }
        for i in (0..n).rev() {
            depth[i] = u64::from(jobs[i].cost.max(1))
                + next[i].iter().map(|&j| depth[j]).max().unwrap_or_default();
            if remaining[i] == 0 {
                ready.push((depth[i], std::cmp::Reverse(i)));
            }
        }
        Ok(Self {
            jobs: jobs.into_iter().map(Some).collect(),
            outputs: vec![None; n],
            next,
            remaining,
            depth,
            ready,
            stop,
            done,
            started: Instant::now(),
            left: n,
            turn: Instant::now(),
            latency: Duration::ZERO,
            starts: vec![Duration::ZERO; n],
            lanes: vec![None; n],
            timings: vec![Duration::ZERO; n],
        })
    }
    fn complete(&mut self, i: usize, output: Outcome<R>, elapsed: Duration) {
        self.timings[i] = elapsed;
        self.outputs[i] = Some(output);
        self.left -= 1;
        for &child in &self.next[i] {
            self.remaining[child] -= 1;
            if self.remaining[child] == 0 {
                self.ready
                    .push((self.depth[child], std::cmp::Reverse(child)));
            }
        }
        if self.left == 0 {
            // Count actual concurrent intervals, excluding queued/failed dependencies.
            let mut edges = Vec::with_capacity(self.timings.len() * 2);
            for (&start, &len) in self.starts.iter().zip(&self.timings) {
                if !len.is_zero() {
                    edges.extend([(start, 1i32), (start + len, -1)]);
                }
            }
            edges.sort_unstable();
            let mut live = 0;
            let mut peak = 0;
            for (_, step) in edges {
                live += step;
                peak = peak.max(live);
            }
            let _ = self.done.send(Report {
                elapsed: self.started.elapsed(),
                peak: peak as usize,
                starts: std::mem::take(&mut self.starts),
                lanes: std::mem::take(&mut self.lanes),
                busy: self.timings.iter().sum(),
                timings: std::mem::take(&mut self.timings),
                results: self.outputs.drain(..).flatten().collect(),
            });
        }
    }
    fn take(&mut self, graph: usize) -> Option<Task<T, R>> {
        while let Some((_, std::cmp::Reverse(node))) = self.ready.pop() {
            let job = self.jobs[node].take()?;
            if self.stop.cancelled() || job.cancel.cancelled() {
                self.complete(node, Err("cancelled".into()), Duration::ZERO);
                continue;
            }
            let inputs = job
                .after
                .iter()
                .map(|&i| {
                    self.outputs[i]
                        .as_ref()
                        .cloned()
                        .unwrap_or_else(|| Err("missing dependency".into()))
                })
                .collect::<Result<Vec<_>, _>>();
            match inputs {
                Err(error) => self.complete(node, Err(error), Duration::ZERO),
                Ok(inputs) => {
                    self.turn = Instant::now();
                    return Some(Task {
                        graph,
                        node,
                        work: job.work,
                        inputs,
                        stop: self.stop.clone(),
                        cancel: job.cancel,
                    });
                }
            }
        }
        None
    }
}

pub struct Conductor<T, R> {
    tx: Sender<Signal<T, R>>,
    thread: Option<JoinHandle<()>>,
    width: usize,
}
pub fn parallelism() -> usize {
    thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(2).max(1))
}

impl<T: Send + 'static, R: Send + Sync + 'static> Conductor<T, R> {
    pub fn new<F, W>(limit: usize, create: F) -> std::io::Result<Self>
    where
        F: Fn() -> W + Send + Sync + 'static,
        W: FnMut(T, Vec<Arc<R>>) -> Result<R, String> + 'static,
    {
        Self::with_idle_timeout(limit, None, create)
    }

    /// Drop expensive thread-local state after an idle spell. The thread
    /// stays parked until a new task needs a fresh context.
    pub fn with_idle_timeout<F, W>(
        limit: usize,
        idle_timeout: Option<Duration>,
        create: F,
    ) -> std::io::Result<Self>
    where
        F: Fn() -> W + Send + Sync + 'static,
        W: FnMut(T, Vec<Arc<R>>) -> Result<R, String> + 'static,
    {
        let width = parallelism().min(limit.max(1));
        let (tx, rx) = mpsc::channel();
        let create = Arc::new(create);
        let mut workers = Vec::new();
        let mut handles = Vec::new();
        for index in 0..width {
            let create = create.clone();
            let inbox = tx.clone();
            let (send, recv) = mpsc::channel::<Task<T, R>>();
            let handle = thread::Builder::new()
                .name(format!("musician-{index}"))
                .spawn(move || {
                    let mut run = None;
                    loop {
                        let task = if let Some(timeout) = idle_timeout.filter(|_| run.is_some()) {
                            match recv.recv_timeout(timeout) {
                                Ok(task) => task,
                                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                                Err(mpsc::RecvTimeoutError::Timeout) => {
                                    run = None;
                                    continue;
                                }
                            }
                        } else if let Ok(task) = recv.recv() {
                            task
                        } else {
                            break;
                        };
                        let start = Instant::now();
                        let output = if task.stop.cancelled() || task.cancel.cancelled() {
                            Err("cancelled".into())
                        } else {
                            let value =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    let execute = run.get_or_insert_with(|| create());
                                    execute(task.work, task.inputs)
                                }))
                                .unwrap_or_else(|_| Err("musician panicked".into()))
                                .map(Arc::new);
                            if task.stop.cancelled() || task.cancel.cancelled() {
                                Err("cancelled".into())
                            } else {
                                value
                            }
                        };
                        if inbox
                            .send(Signal::Done(
                                index,
                                task.graph,
                                task.node,
                                output,
                                start,
                                start.elapsed(),
                            ))
                            .is_err()
                        {
                            break;
                        }
                    }
                })?;
            workers.push(send);
            handles.push(handle);
        }
        let thread = thread::Builder::new()
            .name("conductor".into())
            .spawn(move || {
                coordinate(rx, workers);
                for handle in handles {
                    let _ = handle.join();
                }
            })?;
        Ok(Self {
            tx,
            thread: Some(thread),
            width,
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn play(&self, jobs: Vec<Job<T>>) -> Result<Performance<R>, String> {
        self.play_with(jobs, Duration::ZERO)
    }

    /// A bounded scheduling hint. Older work eventually outranks newer work.
    pub fn play_with(
        &self,
        jobs: Vec<Job<T>>,
        latency: Duration,
    ) -> Result<Performance<R>, String> {
        let (done, finished) = mpsc::channel();
        let cancel = Cancellation::default();
        let mut graph = Graph::build(jobs, cancel.clone(), done)?;
        graph.latency = latency.min(Duration::from_millis(32));
        self.tx
            .send(Signal::Submit(Box::new(graph)))
            .map_err(|_| "conductor stopped")?;
        Ok(Performance { cancel, finished })
    }
}
impl<T, R> Drop for Conductor<T, R> {
    fn drop(&mut self) {
        let _ = self.tx.send(Signal::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn coordinate<T, R>(rx: Receiver<Signal<T, R>>, workers: Vec<Sender<Task<T, R>>>) {
    let mut idle: Vec<_> = (0..workers.len()).collect();
    let mut scores = std::collections::HashMap::<usize, Graph<T, R>>::new();
    let mut ready = VecDeque::new();
    let mut serial = 0;
    while let Ok(signal) = rx.recv() {
        match signal {
            Signal::Shutdown => break,
            Signal::Submit(graph) => {
                serial += 1;
                scores.insert(serial, *graph);
                ready.push_back(serial);
            }
            Signal::Done(worker, key, i, result, start, time) => {
                idle.push(worker);
                if let Some(graph) = scores.get_mut(&key) {
                    graph.starts[i] = start.duration_since(graph.started);
                    graph.lanes[i] = Some(worker);
                    let was_empty = graph.ready.is_empty();
                    graph.complete(i, result, time);
                    if graph.left == 0 {
                        scores.remove(&key);
                    } else if was_empty && !graph.ready.is_empty() {
                        ready.push_back(key);
                    }
                }
            }
        }
        // Oldest turn first at equal urgency. No thread waits on a dependency.
        while !idle.is_empty() && !ready.is_empty() {
            let first = ready
                .iter()
                .enumerate()
                .min_by_key(|(_, id)| {
                    let score = &scores[id];
                    score.turn + score.latency
                })
                .map_or(0, |(i, _)| i);
            let Some(key) = ready.remove(first) else {
                break;
            };
            let Some(graph) = scores.get_mut(&key) else {
                continue;
            };
            if let Some(task) = graph.take(key) {
                let Some(worker) = idle.pop() else { return };
                if workers[worker].send(task).is_err() {
                    return;
                }
            }
            if !graph.ready.is_empty() {
                ready.push_back(key);
            }
            if graph.left == 0 {
                scores.remove(&key);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn idle_musician_releases_its_context_and_can_take_another_job() {
        struct Context(Sender<()>);
        impl Drop for Context {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let (released, event) = mpsc::channel();
        let pool = Conductor::with_idle_timeout(1, Some(Duration::from_millis(10)), move || {
            let context = Context(released.clone());
            move |v: usize, _: Vec<Arc<usize>>| {
                let _keep = &context;
                Ok(v)
            }
        })
        .expect("start");
        for value in [7, 42] {
            let result = pool
                .play(vec![Job::new(value, vec![])])
                .expect("play")
                .finished
                .recv_timeout(Duration::from_secs(3))
                .expect("report");
            assert_eq!(result.results, [Ok(Arc::new(value))]);
            event
                .recv_timeout(Duration::from_secs(3))
                .expect("released");
        }
    }

    #[test]
    fn runs_fan_in_preserves_input_order_and_isolates_failures() {
        let pool = Conductor::new(4, || {
            |v: i32, inputs: Vec<Arc<i32>>| {
                if v < 0 {
                    Err("failure".to_string())
                } else {
                    Ok(inputs.iter().fold(v, |a, b| 10 * a + **b))
                }
            }
        })
        .expect("start");
        let jobs = vec![
            Job::new(1, vec![]),
            Job::new(2, vec![]),
            Job::new(0, vec![1, 0]),
            Job::new(-1, vec![]),
            Job::new(0, vec![3]),
        ];
        let results = pool
            .play(jobs)
            .expect("play")
            .finished
            .recv()
            .expect("report")
            .results;
        assert_eq!(results[2], Ok(Arc::new(21)));
        assert_eq!(results[4], Err("failure".into()));
        assert!(pool.play(vec![Job::new(1, vec![0])]).is_err());
    }
    #[test]
    fn cancellation_and_longest_path() {
        let pool = Conductor::new(1, || |v: usize, _: Vec<Arc<usize>>| Ok(v)).expect("start");
        let job = Job::new(1, vec![]);
        job.cancel.cancel();
        let jobs = vec![
            job,
            Job::new(2, vec![]),
            Job::new(3, vec![1]),
            Job::new(4, vec![0]),
        ];
        let (tx, _) = mpsc::channel::<Report<usize>>();
        let mut graph = Graph::build(jobs, Cancellation::default(), tx).expect("build");
        assert_eq!(graph.take(0).expect("ready").node, 1);
        let job = Job::new(42, vec![]);
        job.cancel.cancel();
        let report = pool
            .play(vec![job, Job::new(1, vec![0])])
            .expect("play")
            .finished
            .recv()
            .expect("report");
        assert!(report.results.iter().all(Result::is_err));
    }
}
