import { _native, _now } from "./transport.ts";
import { Baton, Harmony, encode, decode } from "./orchestra-wire.ts";

export interface OrchestraStats {
  jobs: number;
  musicians: number;
  peak: number;
  elapsedMs: number;
  busyMs: number;
  deliveryMs: number;
  startMs: number[];
  lanes: (number | null)[];
  jobMs: number[];
}
export interface PerformanceOptions {
  supersede?: string;
  urgency?: "background" | "normal" | "urgent";
  deadlineMs?: number;
}
type Args<A extends unknown[]> = { [K in keyof A]: A[K] | Performance<A[K]> | Harmony<A[K]> };
type Operation = "" | "map" | "reduce" | "finale";
type WorkerFn = (...args: any[]) => any;
const functions = new WeakMap<object, WorkerFn>();
const cost = new WeakMap<object, number>();
let last: OrchestraStats | undefined;

export class Cancelled extends Error {
  constructor() {
    super("Orchestra performance cancelled");
    this.name = "Cancelled";
  }
}

export class Composition<A extends unknown[], R> {
  constructor(
    readonly module: string,
    readonly name: string,
  ) {}
  play(...args: Args<A>): Performance<R> {
    return root.perform(this, ...args);
  }
  schedule(...args: Args<A>): { composition: Composition<A, R>; args: Args<A> } {
    return { composition: this, args };
  }
}
type Synchronous<R> = R extends PromiseLike<unknown> ? never : R;
function compose<A extends unknown[], R>(fn: (...args: A) => R & Synchronous<R>): Composition<A, R>;
function compose<A extends unknown[], R>(
  fn: (...args: A) => R,
  module?: string,
  name?: string,
): Composition<A, R> {
  if (!module || !name)
    throw Error("Declare Orchestra.compose as an exported const in a worker module");
  const composition = new Composition<A, R>(module, name);
  functions.set(composition, fn);
  return composition;
}

/** Worker entry. Never resolves a function by evaluating mod-provided text. */
export function _perform(
  exports: Record<string, unknown>,
  [name, op, wire]: [string, Operation, string[]],
): string {
  const item = Object.hasOwn(exports, name) ? exports[name] : undefined;
  const fn = typeof item === "function" ? item : functions.get(item as object);
  if (!fn) throw Error("Missing Orchestra export " + name);
  const args = wire.map(decode);
  if (op === "map") {
    const rest = args.slice(1);
    return encode(args[0].map((v: any) => fn(v, ...rest)));
  }
  if (op === "finale")
    return encode(fn(Object.fromEntries(args[0].map((k: string, i: number) => [k, args[i + 1]]))));
  if (op === "reduce") return encode(args[0].reduce((a: any, b: any) => fn(a, b)));
  return encode(fn(...args));
}

export interface Performance<T> extends PromiseLike<T> {
  readonly status: "queued" | "running" | "completed" | "cancelled" | "failed";
  readonly completed: boolean;
  readonly result: T;
  readonly stats?: OrchestraStats;
  cancel(): void;
  join(): Promise<void>;
}
class Job<T> implements Performance<T> {
  status: Performance<T>["status"] = "queued";
  stats?: OrchestraStats;
  private value?: T;
  private resolve!: (v: T) => void;
  private reject!: (e: unknown) => void;
  private readonly promise = new Promise<T>((resolve, reject) => {
    this.resolve = resolve;
    this.reject = reject;
  });
  stop?: () => void;
  constructor(readonly owner: Ensemble) {
    owner.track(this);
    // The parent observes every failure even if nobody awaits this job.
    void this.promise.catch(() => {});
  }
  get completed() {
    return this.status === "completed";
  }
  get result(): T {
    if (!this.completed) throw Error("Performance has no result");
    return this.value as T;
  }
  then<U = T, V = never>(
    yes?: ((v: T) => U | PromiseLike<U>) | null,
    no?: ((e: any) => V | PromiseLike<V>) | null,
  ): Promise<U | V> {
    return this.promise.then(yes, no);
  }
  async join() {
    await this.promise.then(
      () => {},
      () => {},
    );
  }
  get active() {
    return this.status === "queued" || this.status === "running";
  }
  finish(value: T) {
    if (this.active) {
      this.status = "completed";
      this.value = value;
      this.stop = undefined;
      this.resolve(value);
      this.owner.untrack(this);
    }
  }
  fail(error: unknown) {
    if (!this.active) return;
    this.status = error instanceof Cancelled ? "cancelled" : "failed";
    this.stop = undefined;
    this.reject(error);
    this.owner.untrack(this, error);
  }
  cancel() {
    if (this.active) {
      this.stop?.();
      this.fail(new Cancelled());
    }
  }
}

type Work = {
  module: string;
  name: string;
  args: number[];
  operation: Operation;
  hidden: boolean;
  cost: number;
};
type Answer = {
  id: number;
  results: ({ value: string } | { error: string } | null)[];
  stats: OrchestraStats;
};
let serial = 0;
const submitted = new Map<number, Batch>();
function request(action: string, data: object = {}): any {
  return _native("orchestra", { action, ...data });
}

// Keep reduction grouping independent of the host's thread count. Each
// chunk contributes one leaf and one combine job in a reduction tree.
const collectionChunks = 32;

class Batch {
  readonly id = ++serial;
  nodes: Work[] = [];
  jobs: Job<any>[] = [];
  values: string[] = [];
  private shared = new Map<Harmony<any>, number>();
  private sizes: object[] = [];
  private sent = false;
  constructor(private options: PerformanceOptions) {}
  add(
    job: Job<any>,
    composition: Composition<any, any>,
    args: unknown[],
    operation: Operation = "",
    hidden = false,
  ) {
    if (this.nodes.length >= 256) throw Error("A score supports up to 256 jobs");
    const refs = args.map((arg) => {
      if (arg instanceof Job) {
        const index = this.jobs.indexOf(arg);
        if (index < 0) throw Error("Dependency belongs to a different score");
        return index;
      }
      if (arg instanceof Harmony) {
        const ref = this.shared.get(arg);
        if (ref !== undefined && !(arg instanceof Baton)) return ref;
        const index = -this.values.push(arg.read());
        this.shared.set(arg, index);
        return index;
      }
      return -this.values.push(encode(arg));
    });
    const index = this.jobs.length;
    this.jobs.push(job);
    this.sizes.push(composition);
    this.nodes.push({
      module: composition.module,
      name: composition.name,
      operation,
      hidden,
      args: refs,
      cost: Math.min(1000000, Math.max(1, Math.round(cost.get(composition) ?? 100))),
    });
    job.stop = () => {
      if (this.sent) request("cancel", { id: this.id, index });
    };
  }
  submit() {
    if (!this.jobs.some((j) => j.active)) return;
    try {
      const delay =
        this.options.urgency === "urgent" ? 0 : this.options.urgency === "background" ? 32 : 8;
      const latency = Math.max(0, Math.floor(Math.min(delay, this.options.deadlineMs ?? delay)));
      const data = request("submit", {
        id: this.id,
        nodes: this.nodes,
        values: this.values,
        latency,
      });
      if (!data.available) throw Error("Orchestra workers unavailable on this platform");
      this.sent = true;
      submitted.set(this.id, this);
      this.jobs.forEach((job, index) => {
        if (job.active) job.status = "running";
        else request("cancel", { id: this.id, index });
      });
      this.values = [];
      this.shared.clear();
    } catch (error) {
      this.fail(error);
    }
  }
  fail(error: unknown) {
    for (const job of this.jobs) job.fail(error);
  }
  accept(answer: Answer) {
    last = answer.stats;
    this.sent = false;
    this.jobs.forEach((job, i) => {
      job.stats = answer.stats;
      const measured = answer.stats.jobMs[i]! * 1000;
      const key = this.sizes[i]!;
      if (measured > 0) cost.set(key, 0.8 * (cost.get(key) ?? measured) + 0.2 * measured);
      const result = answer.results[i];
      if (!job.active) return;
      if (result && "error" in result)
        job.fail(result.error === "cancelled" ? new Cancelled() : Error(result.error));
      else {
        try {
          job.finish(result ? decode(result.value) : undefined);
        } catch (error) {
          job.fail(error);
        }
      }
    });
  }
}
const rests = new Map<Job<void>, number>();
export function _advanceOrchestra(seconds: number) {
  for (const [job, ms] of rests) {
    if (ms <= seconds * 1000) {
      rests.delete(job);
      job.finish(undefined);
    } else rests.set(job, ms - seconds * 1000);
  }
  for (let i = 0; i < 4 && submitted.size; i++) {
    const start = _now();
    const answer: Answer | null = request("poll");
    if (!answer) break;
    const batch = submitted.get(answer.id);
    submitted.delete(answer.id);
    batch?.accept(answer);
    answer.stats.deliveryMs = _now() - start;
  }
}
type Block<T> = (scope: Ensemble) => T | PromiseLike<T>;
export class Ensemble {
  private children = new Set<Job<any>>();
  private named = new Map<string, Job<any>>();
  private batch?: Batch;
  private closed = false;
  private failure: unknown;
  constructor(
    private supervised = false,
    private options: PerformanceOptions = {},
  ) {}
  get active(): boolean {
    return !this.closed;
  }
  /** @internal */
  replace(key: string, job: Job<any>) {
    this.named.get(key)?.cancel();
    this.named.set(key, job);
    void job.join().then(() => {
      if (this.named.get(key) === job) this.named.delete(key);
    });
  }
  /** @internal */
  track(job: Job<any>) {
    if (this.closed) throw new Cancelled();
    this.children.add(job);
  }
  /** @internal */
  untrack(job: Job<any>, error?: unknown) {
    this.children.delete(job);
    if (error !== undefined && !(error instanceof Cancelled) && !this.supervised && !this.closed) {
      this.failure = error;
      this.cancel();
    }
  }
  cancel(): void {
    this.closed = true;
    for (const job of this.children) job.cancel();
  }
  async join(): Promise<void> {
    while (this.children.size) await Promise.all([...this.children].map((c) => c.join()));
    if (this.failure !== undefined) throw this.failure;
  }
  rest(ms: number): Performance<void> {
    if (!Number.isFinite(ms) || ms < 0) throw Error("Invalid rest duration");
    const job = new Job<void>(this);
    rests.set(job, ms);
    job.stop = () => rests.delete(job);
    return job;
  }
  private queue<T>(task: Composition<any, T>, args: unknown[], operation: Operation = ""): Job<T> {
    const job = new Job<T>(this);
    const append = (inputs: unknown[]) => {
      if (!job.active) return;
      try {
        if (!this.batch) {
          const batch = (this.batch = new Batch(this.options));
          void Promise.resolve().then(() => {
            this.batch = undefined;
            batch.submit();
          });
        }
        this.batch.add(job, task, inputs, operation);
      } catch (error) {
        job.fail(error);
      }
    };
    if (args.some((arg) => arg instanceof Job && !this.batch?.jobs.includes(arg)))
      void Promise.all(args).then(append, (e) => job.fail(e));
    else append(args);
    return job;
  }
  /** @internal */
  finale<R>(task: Composition<any, R>, keys: string[], values: Performance<any>[]): Performance<R> {
    return this.queue(task, [keys, ...values], "finale");
  }
  perform<A extends unknown[], T>(task: Composition<A, T>, ...args: Args<A>): Performance<T> {
    return this.queue(task, args);
  }
  play<T>(block: Block<T>, options?: PerformanceOptions): Performance<T>;
  play<A extends unknown[], T>(task: Composition<A, T>, ...args: Args<A>): Performance<T>;
  play(target: Block<any> | Composition<any, any>, ...args: any[]): Performance<any> {
    return target instanceof Composition
      ? this.queue(target, args)
      : this.ensemble(target, args[0]);
  }
  ensemble<T>(
    block: Block<T>,
    options: PerformanceOptions = {},
    supervised = false,
  ): Performance<T> {
    const job = new Job<T>(this);
    const key = options.supersede;
    if (key) this.replace(key, job);
    const child = new Ensemble(supervised, { ...this.options, ...options });
    job.stop = () => child.cancel();
    job.status = "running";
    const run = async () => {
      try {
        const value = await block(child);
        await child.join();
        if (child.closed) throw new Cancelled();
        job.finish(value);
      } catch (error) {
        child.cancel();
        job.fail(child.failure ?? error);
      } finally {
        child.closed = true;
      }
    };
    void run();
    return job;
  }
  supervise<T>(block: Block<T>): Performance<T> {
    return this.ensemble(block, {}, true);
  }
  map<A, B, P extends unknown[]>(
    items: readonly A[],
    task: Composition<[A, ...P], B>,
    ...extra: P
  ): Performance<B[]> {
    return this.ensemble(async (scope) => {
      const size = Math.max(1, Math.ceil(items.length / collectionChunks));
      const jobs: Job<B[]>[] = [];
      for (let i = 0; i < items.length; i += size)
        jobs.push(
          scope.queue(
            task as unknown as Composition<any, B[]>,
            [items.slice(i, i + size), ...extra],
            "map",
          ),
        );
      return (await Promise.all(jobs)).flat();
    });
  }
  reduce<T>(items: readonly T[], task: Composition<[T, T], T>, initial: T): Performance<T> {
    return this.ensemble(async (scope) => {
      const size = Math.max(1, Math.ceil(items.length / collectionChunks));
      let jobs: Array<Job<T> | T> = [initial];
      for (let i = 0; i < items.length; i += size)
        jobs.push(scope.queue(task, [items.slice(i, i + size)], "reduce"));
      while (jobs.length > 1) {
        const next: Array<Job<T> | T> = [];
        for (let i = 0; i < jobs.length; i += 2)
          next.push(i + 1 < jobs.length ? scope.queue(task, [jobs[i], jobs[i + 1]]) : jobs[i]!);
        jobs = next;
      }
      return await jobs[0]!;
    });
  }
  refrain<T>(hz: number, block: Block<T>): Performance<void> {
    if (!Number.isFinite(hz) || hz <= 0) throw Error("Invalid tempo");
    return this.play(async (scope) => {
      while (scope.active) {
        const delay = scope.rest(1000 / hz);
        await scope.ensemble(block);
        await delay;
      }
    });
  }
}

class Note<T> {
  constructor(readonly index: number) {}
  declare readonly type: T;
}
type Notes<A extends unknown[]> = { [K in keyof A]: A[K] | Note<A[K]> };
class Builder {
  nodes: { task: Composition<any, any>; args: unknown[] }[] = [];
  add<A extends unknown[], R>(task: Composition<A, R>, ...args: Notes<A>): Note<R> {
    return new Note<R>(this.nodes.push({ task, args }) - 1);
  }
}
export class Score<I, R> {
  private readonly builder = new Builder();
  private readonly output: number;
  constructor(build: (b: Builder, input: Note<I>) => Note<R>) {
    this.output = build(this.builder, new Note<I>(-1)).index;
    if (this.output < 0 || this.output !== this.builder.nodes.length - 1)
      throw Error("Return the final job of the score");
    const used = new Set([this.output]);
    for (let i = this.output; i >= 0; i--) {
      if (!used.has(i)) throw Error("Unused job in score");
      for (const arg of this.builder.nodes[i]!.args) if (arg instanceof Note) used.add(arg.index);
    }
  }
  play(input: I, scope: Ensemble = root, options: PerformanceOptions = {}): Performance<R> {
    const batch = new Batch(options);
    const snapshot = new Harmony(input);
    try {
      for (const [i, node] of this.builder.nodes.entries()) {
        const args = node.args.map((a) =>
          a instanceof Note ? (a.index < 0 ? snapshot : batch.jobs[a.index]) : a,
        );
        const job = new Job<any>(scope);
        try {
          batch.add(job, node.task, args, "", i !== this.output);
        } catch (e) {
          job.fail(e);
          throw e;
        }
      }
      const result = batch.jobs[this.output]!;
      if (options.supersede) scope.replace(options.supersede, result);
      result.stop = () => request("cancel", { id: batch.id });
      batch.submit();
      return result;
    } catch (e) {
      batch.fail(e);
      throw e;
    }
  }
}
const root = new Ensemble(true);
const components = new WeakMap<object, Ensemble>();
const disposed = new WeakSet<object>();
export function _componentScope(owner: object): Ensemble {
  if (disposed.has(owner)) throw new Cancelled();
  let scope = components.get(owner);
  if (!scope) {
    scope = new Ensemble(true);
    components.set(owner, scope);
  }
  return scope;
}
export function _disposeScope(owner: object) {
  disposed.add(owner);
  components.get(owner)?.cancel();
}
export function _stopOrchestra() {
  root.cancel();
  for (const batch of submitted.values()) batch.fail(new Cancelled());
  submitted.clear();
}

type Scheduled = ReturnType<Composition<any, any>["schedule"]>;
type Results<S extends Record<string, Scheduled>> = {
  [K in keyof S]: S[K]["composition"] extends Composition<any, infer T> ? T : never;
};
export const Orchestra = {
  compose,
  composition<A extends unknown[], T>(module: string, name: string) {
    return new Composition<A, T>(module, name);
  },
  get available(): boolean {
    return request("available").available;
  },
  /** Automatic worker capacity, or zero when jobs are unavailable. */
  get musicians(): number {
    return request("available").musicians ?? 0;
  },
  latest(): OrchestraStats | undefined {
    return last;
  },
  play: root.play.bind(root),
  perform: root.perform.bind(root),
  ensemble: root.ensemble.bind(root),
  supervise: root.supervise.bind(root),
  map: root.map.bind(root),
  reduce: root.reduce.bind(root),
  refrain: root.refrain.bind(root),
  rest: root.rest.bind(root),
  harmony<T>(value: T) {
    return new Harmony(value);
  },
  pass<T>(value: T) {
    return new Baton(value);
  },
  score<I, R>(build: (b: Builder, input: Note<I>) => Note<R>) {
    return new Score(build);
  },
  chord<S extends Record<string, Scheduled>>(tasks: S) {
    return {
      finale<T>(task: Composition<[Results<S>], T>) {
        return {
          play: () =>
            root.ensemble(async (scope) => {
              const entries = Object.entries(tasks).map(
                ([k, v]) => [k, scope.perform(v.composition, ...v.args)] as const,
              );
              return scope.finale(
                task,
                entries.map((e) => e[0]),
                entries.map((e) => e[1]),
              );
            }),
        };
      },
    };
  },
};
