import ts from "typescript";

type Hook = {
  target: string;
  method: string;
  point: string;
  call: string;
  options: Record<string, string | number | boolean>;
  source: string;
};
const parse = (path: string, text: string) =>
  ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true);
function literal(n?: ts.Expression): string | number | boolean {
  if (n && ts.isStringLiteral(n)) return n.text;
  if (n && ts.isNumericLiteral(n)) return Number(n.text);
  if (n?.kind === ts.SyntaxKind.TrueKeyword) return true;
  if (n?.kind === ts.SyntaxKind.FalseKeyword) return false;
  throw Error("Mixin arguments must be literals");
}
function markers(node: ts.ClassDeclaration | ts.MethodDeclaration) {
  return (ts.getDecorators(node) ?? []).map((d) => d.expression).filter(ts.isCallExpression);
}
function describe(path: string, source: string, alias: string): Hook[] {
  const file = parse(path, source),
    hooks: Hook[] = [];
  for (const cls of file.statements) {
    if (!ts.isClassDeclaration(cls)) continue;
    const mixin = markers(cls).find((m) => m.expression.getText(file) === "Mixin");
    if (!mixin) continue;
    if (!cls.name || !cls.modifiers?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword))
      throw Error(path + ": export the named mixin class");
    const target = String(literal(mixin.arguments[0]));
    for (const method of cls.members) {
      if (!ts.isMethodDeclaration(method)) continue;
      for (const decorator of markers(method)) {
        const kind = decorator.expression.getText(file);
        if (!["Inject", "Wrap", "Redirect"].includes(kind)) continue;
        if (
          !ts.isIdentifier(method.name) ||
          !method.modifiers?.some((m) => m.kind === ts.SyntaxKind.StaticKeyword)
        )
          throw Error(path + ": use named static mixin methods");
        const [name, at, opts] = decorator.arguments;
        const point = kind === "Inject" ? at?.getText(file).replace(/^At\./, "") : kind;
        if (
          !point ||
          ![
            "HEAD",
            "TAIL",
            "RETURN",
            "BEFORE_INVOKE",
            "AFTER_INVOKE",
            "FIELD_READ",
            "FIELD_WRITE",
            "CONSTANT",
            "Wrap",
            "Redirect",
          ].includes(point)
        )
          throw Error(path + ": invalid injection point");
        const options: Hook["options"] = Object.create(null);
        const obj = kind === "Inject" ? opts : at;
        if (obj) {
          if (!ts.isObjectLiteralExpression(obj)) throw Error(path + ": expected literal options");
          for (const property of obj.properties) {
            if (!ts.isPropertyAssignment(property))
              throw Error(path + ": expected literal property");
            options[property.name.getText(file)] = literal(property.initializer);
          }
        }
        if (options.cancellable && !["HEAD", "TAIL", "RETURN"].includes(point))
          throw Error(path + ": cancellation requires HEAD, TAIL or RETURN");
        if (
          options.ordinal !== undefined &&
          (typeof options.ordinal !== "number" ||
            !Number.isSafeInteger(options.ordinal) ||
            options.ordinal < 0 ||
            point === "HEAD" ||
            point === "Wrap")
        )
          throw Error(path + ": invalid ordinal for " + point);
        const selection =
          point === "Redirect" || point.endsWith("_INVOKE")
            ? "invoke"
            : point.startsWith("FIELD_")
              ? "field"
              : point === "CONSTANT"
                ? "constant"
                : undefined;
        if (
          selection &&
          (selection === "constant"
            ? !["number", "string"].includes(typeof options.constant)
            : typeof options[selection] !== "string" || !options[selection])
        )
          throw Error(path + ": " + point + " requires " + selection);
        if (options.cancellable !== undefined && typeof options.cancellable !== "boolean")
          throw Error(path + ": expected boolean cancellable");
        for (const key of Object.keys(options))
          if (
            key !== selection &&
            key !== "ordinal" &&
            !(key === "cancellable" && !selection && point !== "Wrap")
          )
            throw Error(path + ": unexpected option " + key + " for " + point);
        hooks.push({
          target,
          method: String(literal(name)),
          point,
          options,
          call: alias + "." + cls.name.text + "." + method.name.text,
          source: path,
        });
      }
    }
  }
  if (!hooks.length) throw Error(path + ": no mixin hooks found");
  return hooks;
}
type Change = { start: number; end: number; text: string };
function rewrite(text: string, start: number, end: number, changes: Change[]) {
  let right = end,
    out = "";
  for (const change of changes.sort((a, b) => b.start - a.start)) {
    if (change.end > right)
      throw Error("Overlapping mixin targets. Choose more specific selectors");
    out = change.text + text.slice(change.end, right) + out;
    right = change.start;
  }
  return text.slice(start, right) + out;
}
function body(
  file: ts.SourceFile,
  fn: ts.MethodDeclaration | ts.FunctionDeclaration,
  hooks: Hook[],
): Change {
  const block = fn.body!;
  if (!supported(fn)) throw Error("Generator or destructured mixin target is unsupported");
  const async = fn.modifiers?.some((m) => m.kind === ts.SyntaxKind.AsyncKeyword);
  const args = fn.parameters.map((p) => p.name.getText(file)).filter((x) => x !== "this");
  let prefix = "__wm";
  while (file.text.includes(prefix)) prefix += "_";
  const ctx = prefix + "Context",
    cancel = prefix + "Cancel",
    done = prefix + "Done",
    run = prefix + "Run";
  const calls = (hs: Hook[]) =>
    hs
      .map(
        (h) =>
          `${h.call}({...${ctx},get returnValue(){return ${ctx}.returnValue},set returnValue(v){${ctx}.returnValue=v},cancel:${h.options.cancellable ? cancel : '()=>{throw Error("Not cancellable")}'}});${h.options.cancellable ? `if(${done})return ${ctx}.returnValue;` : ""}`,
      )
      .join("");
  const start = block.getStart(file) + 1,
    end = block.end - 1;
  const edits: Change[] = [],
    returns: ts.ReturnStatement[] = [];
  const matches = new Map<Hook, number>(),
    applied = new Set<Hook>();
  function visit(n: ts.Node) {
    if (ts.isFunctionLike(n) || ts.isClassLike(n)) return;
    if (ts.isReturnStatement(n)) returns.push(n);
    const selected: Hook[] = [];
    for (const h of hooks) {
      const o = h.options;
      let match = false;
      if (["BEFORE_INVOKE", "AFTER_INVOKE", "Redirect"].includes(h.point))
        match = ts.isCallExpression(n) && n.expression.getText(file) === o.invoke;
      if (
        h.point === "FIELD_READ" &&
        ts.isPropertyAccessExpression(n) &&
        n.getText(file) === o.field
      ) {
        const p = n.parent;
        match =
          !(
            ts.isBinaryExpression(p) &&
            p.left === n &&
            p.operatorToken.kind >= ts.SyntaxKind.FirstAssignment &&
            p.operatorToken.kind <= ts.SyntaxKind.LastAssignment
          ) &&
          !ts.isPostfixUnaryExpression(p) &&
          !ts.isPrefixUnaryExpression(p) &&
          !(ts.isCallExpression(p) && p.expression === n);
      }
      if (h.point === "FIELD_WRITE")
        match =
          ts.isBinaryExpression(n) &&
          n.operatorToken.kind === ts.SyntaxKind.EqualsToken &&
          n.left.getText(file) === o.field;
      if (h.point === "CONSTANT")
        match = (ts.isNumericLiteral(n) || ts.isStringLiteral(n)) && literal(n) === o.constant;
      if (!match) continue;
      const ordinal = matches.get(h) ?? 0;
      matches.set(h, ordinal + 1);
      if (o.ordinal === undefined || o.ordinal === ordinal) {
        selected.push(h);
        applied.add(h);
      }
    }
    if (selected.length) {
      const redirects = selected.filter((h) => h.point === "Redirect");
      if (redirects.length > 1) throw Error("Conflicting redirects for " + n.getText(file));
      const write = ts.isBinaryExpression(n);
      const expr = write ? n.right : n;
      const orig = expr.getText(file);
      const redirect = redirects[0];
      const before = selected.filter((h) => h.point === "BEFORE_INVOKE");
      const after = selected.filter((h) => h.point !== "BEFORE_INVOKE" && h.point !== "Redirect");
      const value = redirect
        ? `${redirect.call}({...${ctx},original:()=> (${orig}),next:()=> (${orig})})`
        : orig;
      edits.push({
        start: expr.getStart(file),
        end: expr.end,
        text: `(()=>{${calls(before)}${ctx}.returnValue=(${value});${calls(after)}return ${ctx}.returnValue})()`,
      });
    }
    ts.forEachChild(n, visit);
  }
  visit(block);
  const last = block.statements[block.statements.length - 1];
  const fallthrough = !last || !ts.isReturnStatement(last);
  function returnCode(expr: string, index: number, tail: boolean) {
    const selected = hooks.filter(
      (h) =>
        (h.point === "RETURN" || (h.point === "TAIL" && tail)) &&
        (h.options.ordinal === undefined || h.options.ordinal === index),
    );
    for (const h of selected) applied.add(h);
    return `{${ctx}.returnValue=(${expr});${calls(selected)}return ${ctx}.returnValue;}`;
  }
  const result: Change[] = [];
  for (const [index, r] of returns.entries()) {
    const inner = edits.filter((e) => e.start >= r.getStart(file) && e.end <= r.end);
    const expr = r.expression
      ? rewrite(file.text, r.expression.getStart(file), r.expression.end, inner)
      : "undefined";
    result.push({ start: r.getStart(file), end: r.end, text: returnCode(expr, index, r === last) });
  }
  const other = edits.filter(
    (e) => !returns.some((r) => e.start >= r.getStart(file) && e.end <= r.end),
  );
  const content = rewrite(file.text, start, end, [...result, ...other]);
  const fall = fallthrough ? returnCode("undefined", returns.length, true) : "";
  for (const h of hooks)
    if (!applied.has(h) && h.point !== "HEAD" && h.point !== "Wrap")
      throw Error(h.source + ": no matching " + h.point + " in " + h.method);
  const props = args
    .map((a) => `get ${a}(){return ${a}},set ${a}(${prefix}Value){${a}=${prefix}Value}`)
    .join(",");
  let wrapped = run + "()";
  for (const h of hooks.filter((h) => h.point === "Wrap").reverse())
    wrapped = `${h.call}({...${ctx},next:()=>${wrapped},original:${run}})`;
  return {
    start,
    end,
    text: `
 let ${done}=false;
 const ${ctx}={self:this,args:{${props}},returnValue:undefined};
 const ${cancel}=v=>{${done}=true;${ctx}.returnValue=v};
 const ${run}=${async ? "async " : ""}()=>{${calls(hooks.filter((h) => h.point === "HEAD"))}
 ${content}
 ${fall}};
 return ${wrapped};
 `,
  };
}
type Callable = ts.MethodDeclaration | ts.FunctionDeclaration;

// Use one definition of an addressable method in Studio and in the weaver.
function visitTargets(
  file: ts.SourceFile,
  accept: (node: Callable, target: string, method: string) => void,
) {
  function visit(n: ts.Node) {
    if ((ts.isFunctionDeclaration(n) || ts.isMethodDeclaration(n)) && n.body && n.name) {
      const cls = ts.isClassLike(n.parent)
        ? n.parent.name?.text
        : ts.isFunctionDeclaration(n) && ts.isSourceFile(n.parent)
          ? ""
          : undefined;
      if (cls !== undefined) accept(n, cls, n.name.getText(file));
    }
    ts.forEachChild(n, visit);
  }
  visit(file);
}

function supported(fn: Callable) {
  return !fn.asteriskToken && fn.parameters.every((p) => ts.isIdentifier(p.name));
}

export function mixinTargets(path: string, source: string) {
  const file = parse(path, source);
  const items = new Map<
    string,
    { target: string; method: string; args: string[]; typed: boolean; reason: string }
  >();
  visitTargets(file, (node, target, method) => {
    const key = JSON.stringify([target, method]);
    const previous = items.get(key);
    if (previous) {
      previous.reason = "Multiple implementations have the same selector";
      return;
    }
    const parent = ts.isClassDeclaration(node.parent) ? node.parent : node;
    const named =
      parent.modifiers?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword) &&
      !parent.modifiers?.some((m) => m.kind === ts.SyntaxKind.DefaultKeyword);
    const typed =
      !!named &&
      !!node.name &&
      ts.isIdentifier(node.name) &&
      !node.modifiers?.some(
        (m) =>
          m.kind === ts.SyntaxKind.PrivateKeyword ||
          m.kind === ts.SyntaxKind.ProtectedKeyword ||
          m.kind === ts.SyntaxKind.StaticKeyword,
      );
    const args = node.parameters.map((p) => p.name.getText(file)).filter((name) => name !== "this");
    items.set(key, {
      target,
      method,
      args,
      typed,
      reason: supported(node) ? "" : "Generators and destructured parameters are unsupported",
    });
  });
  return [...items.values()];
}

export function weave(input: Record<string, string>, origins = new Map<string, string>()) {
  const files = Object.assign(Object.create(null), input);
  const targets = new Map<string, { hooks: Hook[]; imports: string[] }>();
  for (const path of Object.keys(files).sort()) {
    if (!path.startsWith("__whatever_hooks__/")) continue;
    const [, order, id, ...parts] = path.split("/");
    const target = parts.join("/");
    if (!Object.hasOwn(files, target)) throw Error("Missing mixin target " + target);
    const alias = "__whateverMixin" + order;
    const filename = alias + "_" + id + ".ts";
    const module = target.slice(0, target.lastIndexOf("/") + 1) + filename;
    if (Object.hasOwn(files, module)) throw Error("Mixin name collision " + module);
    const entry = targets.get(target) ?? { hooks: [], imports: [] };
    entry.hooks.push(...describe(path, files[path], alias));
    entry.imports.push(`import * as ${alias} from "./${filename}";`);
    files[module] = files[path];
    origins.set(module, id!);
    delete files[path];
    targets.set(target, entry);
  }
  for (const [target, { hooks, imports }] of targets) {
    const file = parse(target, files[target]);
    const changes: Change[] = [];
    const used = new Set<Hook>();
    visitTargets(file, (n, cls, method) => {
      const matched = hooks.filter((h) => h.target === cls && h.method === method);
      if (matched.length) {
        for (const h of matched) {
          if (used.has(h)) throw Error("Ambiguous mixin target " + h.method);
          used.add(h);
        }
        changes.push(body(file, n, matched));
      }
    });
    for (const h of hooks)
      if (!used.has(h)) throw Error(h.source + ": missing target " + h.target + "." + h.method);
    files[target] = imports.join("\n") + "\n" + rewrite(file.text, 0, file.end, changes);
  }
  return files;
}
