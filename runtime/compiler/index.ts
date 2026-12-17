import { hostOptions } from "../src/host-fields.ts";
import ts from "typescript";
import { weave, mixinTargets } from "./mixins.ts";
import { setSources } from "./environment.ts";
import { inspectComponents } from "./components.ts";
import { sdkBindings, sdkName, checkImport } from "./sdks.ts";

type Adapter = ((output: string) => string) | null;
function commonJs(
  source: ts.SourceFile,
  name: string,
  bindings: ReturnType<typeof sdkBindings>,
): Adapter {
  const dependencies = new Set<string>();
  const exports = new Set<string>();
  let usesCommonJs = /\.[cm]?[jt]s$/.test(name) && /\.(cjs|cts)$/.test(name);
  function visit(node: ts.Node): void {
    checkImport(node, name, bindings.imports, bindings.published);
    if (
      ts.isCallExpression(node) &&
      ts.isIdentifier(node.expression) &&
      node.expression.text === "require"
    ) {
      usesCommonJs = true;
      const argument = node.arguments[0];
      if (node.arguments.length !== 1 || !argument || !ts.isStringLiteral(argument))
        throw Error(`${name}: require() needs a literal local source path`);
      dependencies.add(argument.text);
    }
    if (
      ts.isBinaryExpression(node) &&
      node.operatorToken.kind === ts.SyntaxKind.EqualsToken &&
      ts.isPropertyAccessExpression(node.left)
    ) {
      const target = node.left.expression.getText(source);
      if (target === "exports" || target === "module.exports") {
        usesCommonJs = true;
        exports.add(node.left.name.text);
      } else if (node.left.getText(source) === "module.exports") {
        usesCommonJs = true;
        if (ts.isObjectLiteralExpression(node.right))
          for (const property of node.right.properties) {
            if (property.name && ts.isIdentifier(property.name)) exports.add(property.name.text);
          }
      }
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  if (!usesCommonJs) return null;
  const imports = [...dependencies]
    .map(
      (specifier, index) => `import * as __dependency${index} from ${JSON.stringify(specifier)};`,
    )
    .join("\n");
  const cases = [...dependencies]
    .map(
      (specifier, index) =>
        `case ${JSON.stringify(specifier)}:return __dependency${index}.default ?? __dependency${index};`,
    )
    .join("");
  const prelude = `const module={exports:{}};let exports=module.exports;const require=name=>{switch(name){${cases}default:throw Error('Module is not a declared local dependency');}};\n`;
  // The program can mark a .cjs/.cts file as external from its extension.
  // Only an explicit ES module should supply its own exports. A plain
  // module.exports assignment still needs the generated default export.
  const explicitModule = source.statements.some(
    (node) =>
      ts.isImportDeclaration(node) ||
      ts.isImportEqualsDeclaration(node) ||
      ts.isExportDeclaration(node) ||
      ts.isExportAssignment(node) ||
      (ts.canHaveModifiers(node) &&
        ts.getModifiers(node)?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword)),
  );
  if (explicitModule) return (output: string) => imports + "\n" + prelude + output;
  const named = [...exports]
    .filter((value) => value !== "default" && /^[A-Za-z_$][\w$]*$/.test(value))
    .map((value) => `export const ${value}=module.exports[${JSON.stringify(value)}];`)
    .join("\n");
  return (output: string) =>
    imports +
    "\n" +
    prelude +
    "(function(module,exports,require){\n" +
    output +
    "\n})(module,exports,require);\nexport default module.exports;\n" +
    named;
}

declare const __engineCall: (request: string) => string;

// Keep the original module graph and closure over module-local helpers.
// The worker will load this export through the same contained loader.
function compositions(path: string): ts.TransformerFactory<ts.SourceFile> {
  return (ctx) => (source) => {
    const names = new Set<string>();
    for (const statement of source.statements) {
      if (
        !ts.isImportDeclaration(statement) ||
        !ts.isStringLiteral(statement.moduleSpecifier) ||
        statement.moduleSpecifier.text !== "@whatever-engine/api"
      )
        continue;
      const bindings = statement.importClause?.namedBindings;
      if (bindings && ts.isNamedImports(bindings))
        for (const entry of bindings.elements)
          if ((entry.propertyName ?? entry.name).text === "Orchestra") names.add(entry.name.text);
    }
    if (!names.size) return source;
    const visit: ts.Visitor = (node) => {
      if (
        ts.isVariableDeclaration(node) &&
        ts.isIdentifier(node.name) &&
        node.initializer &&
        ts.isCallExpression(node.initializer)
      ) {
        const call = node.initializer,
          target = call.expression;
        if (
          ts.isPropertyAccessExpression(target) &&
          ts.isIdentifier(target.expression) &&
          names.has(target.expression.text) &&
          target.name.text === "compose"
        ) {
          const statement = node.parent.parent;
          if (
            !ts.isVariableStatement(statement) ||
            statement.parent !== source ||
            !statement.modifiers?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword) ||
            !(node.parent.flags & ts.NodeFlags.Const) ||
            call.arguments.length !== 1
          )
            throw Error(path + ": Orchestra.compose requires a top-level exported const");
          return ctx.factory.updateVariableDeclaration(
            node,
            node.name,
            node.exclamationToken,
            node.type,
            ctx.factory.updateCallExpression(call, target, call.typeArguments, [
              ...call.arguments,
              ctx.factory.createStringLiteral(path),
              ctx.factory.createStringLiteral(node.name.text),
            ]),
          );
        }
      }
      return ts.visitEachChild(node, visit, ctx);
    };
    return ts.visitEachChild(source, visit, ctx);
  };
}

export function compileSources(
  files: Record<string, string>,
  owner: string,
  system = false,
  typesOnly = false,
  inspectTargets = false,
  progress = false,
  androidJsc = false,
) {
  const target = system && androidJsc ? ts.ScriptTarget.ES2019 : ts.ScriptTarget.ES2022;
  if (inspectTargets) {
    const inputs = Object.entries(files);
    if (inputs.length !== 1) throw Error("Choose one mixin target script");
    return mixinTargets(inputs[0]![0], inputs[0]![1]);
  }
  const report = (stage: string, file = "", index = 0, count = 0) => {
    if (progress)
      __engineCall(JSON.stringify({ op: "compileProgress", stage, file, index, count }));
  };
  report("Resolving script imports");
  const hooks = new Map<string, string>();
  files = weave(files, hooks);
  const bindings = sdkBindings(files, owner, hooks);
  setSources(files);
  if (typesOnly) {
    const files: Record<string, string> = Object.create(null);
    inspectComponents("/mod", owner, files, bindings.published);
    return files;
  }
  // Reuse the component inspector's source tree for CommonJS and SDK
  // checks. Keep only the small adapter closures across the emit loop.
  const wrappers = new Map<string, Adapter>();
  const definitions = inspectComponents(
    "/mod",
    owner,
    undefined,
    bindings.published,
    report,
    (name, source) => {
      if (files[name] === source.text)
        wrappers.set(name, commonJs(source, sdkName(name) ?? name, bindings));
    },
  );
  const modules: Record<string, string> = Object.create(null);
  const sourceCount = Object.keys(files).length;
  const adapters: string[] = [];
  let index = 0;
  for (const [name, text] of Object.entries(files)) {
    report(
      name.endsWith(".json") ? "Compiling JSON" : "Compiling scripts",
      name,
      ++index,
      sourceCount,
    );
    if (name.endsWith(".json")) {
      // Preserve own keys such as "__proto__" and avoid parsing a geometry
      // or animation table as a large TypeScript syntax tree.
      const data = "JSON.parse(" + JSON.stringify(JSON.stringify(JSON.parse(text))) + ")";
      modules[name] = system
        ? 'System.register([], function (publish) { return { setters: [], execute: function () { publish("default", ' +
          data +
          "); } }; });"
        : "export default " + data + ";";
      continue;
    }
    const key = sdkName(name) ?? name;
    const adapter = wrappers.has(name)
      ? wrappers.get(name)
      : commonJs(ts.createSourceFile(key, text, ts.ScriptTarget.Latest, true), key, bindings);
    // Native JSC uses System.register. Lower ordinary TS/ES modules directly
    // while types and imports are still available to the first transform.
    // Only CommonJS wrappers generate fresh ESM that needs a second pass.
    const direct = system && !adapter;
    const result = ts.transpileModule(text, {
      transformers: text.includes("compose") ? { before: [compositions(key)] } : undefined,
      fileName: name,
      reportDiagnostics: true,
      compilerOptions: {
        target,
        module: direct ? ts.ModuleKind.System : ts.ModuleKind.ESNext,
        ...(direct ? { moduleDetection: ts.ModuleDetectionKind.Force } : {}),
        jsx: ts.JsxEmit.ReactJSX,
        esModuleInterop: true,
        useDefineForClassFields: true,
      },
    });
    const failures =
      result.diagnostics?.filter((d) => d.category === ts.DiagnosticCategory.Error) ?? [];
    if (failures.length)
      throw Error(
        name +
          ": " +
          failures.map((d) => ts.flattenDiagnosticMessageText(d.messageText, "\n")).join("\n"),
      );
    modules[key] =
      (adapter ? adapter(result.outputText) : result.outputText) +
      "\n//# sourceURL=" +
      owner +
      "://" +
      key;
    if (system && adapter) adapters.push(key);
  }
  if (adapters.length) {
    const moduleCount = adapters.length;
    index = 0;
    for (const name of adapters) {
      const source = modules[name]!;
      report("Linking JavaScript modules", name, ++index, moduleCount);
      modules[name] = ts.transpileModule(source, {
        fileName: "module.ts",
        compilerOptions: {
          target,
          module: ts.ModuleKind.System,
          moduleDetection: ts.ModuleDetectionKind.Force,
          verbatimModuleSyntax: true,
        },
      }).outputText;
    }
  }
  // Compiled component metadata retains the native scene schema. Only descriptor
  // keys change spelling. Authored field names and default values are opaque.
  report("Encoding script metadata");
  const nativeDefinitions = definitions.map((definition) => ({
    ...definition,
    fields: definition.fields.map((field) => ({ ...field, schema: hostOptions(field.schema) })),
  }));
  return { definitions: nativeDefinitions, modules, sdk_imports: bindings.imports };
}
(globalThis as any).__compileSources = compileSources;
