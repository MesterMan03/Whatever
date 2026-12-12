import { _send } from "../shared.ts";

/** Public arg type for Console.register().
 * modId and entityId are completed and validated by the engine; handlers receive strings. */
export type ArgType = "string" | "int" | "float" | "bool" | "modId" | "entityId";

/** Argument specification for a command. */
export type ArgSpec = {
  name: string;
  type: ArgType;
  required?: boolean;
  description?: string;
  /** Called to provide autocomplete suggestions for this argument.
   *  Receives the current raw text the user has typed (empty string if nothing yet).
   *  Return a list of candidate strings. Ignored for engine-provided modId/entityId types. */
  suggest?: (current: string) => string[] | Promise<string[]>;
};

/** A command or subcommand specification. */
type ArgumentValue<A extends ArgSpec> = A["type"] extends "bool"
  ? boolean
  : A["type"] extends "int" | "float"
    ? number
    : string;
type CommandArgs<A extends readonly ArgSpec[]> = string extends A[number]["name"]
  ? Record<string, string | number | boolean>
  : {
      [K in A[number] as K["name"]]:
        | ArgumentValue<K>
        | (K extends { required: true } ? never : undefined);
    };
export type CommandSpec<A extends readonly ArgSpec[] = readonly ArgSpec[]> = {
  name: string;
  description?: string;
  subcommands?: CommandSpec[];
  args?: A;
  handler?: (args: CommandArgs<A>) => string | string[] | Promise<string | string[]>;
};

type _ArgSpec = {
  name: string;
  type: Exclude<ArgType, "modId" | "entityId"> | "mod_id" | "entity_id";
  required: boolean;
  description: string;
  has_suggest: boolean;
};

type _CommandNodeSpec = {
  name: string;
  description: string;
  subcommands: _CommandNodeSpec[];
  args: _ArgSpec[];
  has_handler: boolean;
};

// Command state — handlers keyed by dot-joined path (e.g. "mycmd" or "mycmd.sub").
const _cmdHandlers = new Map<string, NonNullable<CommandSpec["handler"]>>();
const _cmdArgSpecs = new Map<string, _ArgSpec[]>();
// Suggesters keyed by "<dot.joined.path>:<arg_index>".
const _argSuggesters = new Map<string, NonNullable<ArgSpec["suggest"]>>();

function _specToInternal(spec: CommandSpec, pathPrefix: string): _CommandNodeSpec {
  const path = pathPrefix ? `${pathPrefix}.${spec.name}` : spec.name;
  const mappedArgs: _ArgSpec[] = (spec.args ?? []).map((a, i) => {
    const engineSuggested = a.type === "modId" || a.type === "entityId";
    if (a.suggest && !engineSuggested) {
      _argSuggesters.set(`${path}:${i}`, a.suggest);
    }
    return {
      name: a.name,
      type: a.type === "modId" ? "mod_id" : a.type === "entityId" ? "entity_id" : a.type,
      required: a.required ?? false,
      description: a.description ?? "",
      has_suggest: !!a.suggest && !engineSuggested,
    };
  });
  if (spec.handler) {
    _cmdHandlers.set(path, spec.handler);
    _cmdArgSpecs.set(path, mappedArgs);
  }
  return {
    name: spec.name,
    description: spec.description ?? "",
    subcommands: (spec.subcommands ?? []).map((s) => _specToInternal(s, path)),
    args: mappedArgs,
    has_handler: !!spec.handler,
  };
}

/** Called by ipc.ts when a CommandInvoke message arrives. */
export async function _handleCommandInvoke(msg: {
  request_id: string;
  command_path: string[];
  args: any[];
}): Promise<void> {
  const handlerKey = msg.command_path.join(".");
  const handler = _cmdHandlers.get(handlerKey);
  const argSpecs = _cmdArgSpecs.get(handlerKey) ?? [];

  const argsRecord: Record<string, string | number | boolean> = {};
  msg.args.forEach((v, i) => {
    const name = argSpecs[i]?.name ?? String(i);
    argsRecord[name] = v as string | number | boolean;
  });

  if (!handler) {
    _send({
      type: "CommandResponse",
      request_id: msg.request_id,
      output: [],
      error: `no handler registered for '${handlerKey}'`,
    });
    return;
  }

  try {
    const result = await handler(argsRecord);
    const lines = Array.isArray(result) ? result : [result];
    _send({ type: "CommandResponse", request_id: msg.request_id, output: lines, error: null });
  } catch (error: unknown) {
    const message = error instanceof Error ? error.message + "\n" + error.stack : String(error);
    _send({ type: "CommandResponse", request_id: msg.request_id, output: [], error: message });
  }
}

/** Called by ipc.ts when an ArgSuggestRequest message arrives. */
export async function _handleArgSuggestRequest(msg: {
  request_id: string;
  command_path: string[];
  arg_index: number;
  current: string;
}): Promise<void> {
  const key = `${msg.command_path.join(".")}:${msg.arg_index}`;
  const suggester = _argSuggesters.get(key);

  let suggestions: string[] = [];
  if (suggester) {
    try {
      suggestions = await suggester(msg.current);
    } catch {
      suggestions = [];
    }
  }

  _send({ type: "ArgSuggestResponse", request_id: msg.request_id, suggestions });
}

/** Register a command that users can invoke from the developer console. */
export const Console = {
  /** Preserve inferred argument names when building nested subcommands. */
  command<const A extends readonly ArgSpec[]>(spec: CommandSpec<A>): CommandSpec {
    return spec as unknown as CommandSpec;
  },
  register<const A extends readonly ArgSpec[]>(spec: CommandSpec<A>): void {
    if (!/^[a-z_]+$/.test(spec.name)) {
      throw new Error(`Console.register: command name '${spec.name}' must match [a-z_]+`);
    }
    const internal = _specToInternal(Console.command(spec), "");
    _send({
      type: "RegisterCommand",
      name: internal.name,
      description: internal.description,
      subcommands: internal.subcommands,
      args: internal.args,
      has_handler: internal.has_handler,
    });
  },
};
