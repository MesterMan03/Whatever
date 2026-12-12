import { hostOptions } from "../src/host-fields.ts";
import ts from "typescript";
import { weave, mixinTargets } from "./mixins.ts";
import { setSources } from "./environment.ts";
import { inspectComponents } from "./components.ts";
import { sdkBindings, sdkName, checkImport } from "./sdks.ts";

function commonJs(
  text: string,
  name: string,
  output: string,
  bindings: ReturnType<typeof sdkBindings>,
): string {
  const source = ts.createSourceFile(name, text, ts.ScriptTarget.Latest, true);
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
  if (!usesCommonJs) return output;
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
  if (ts.isExternalModule(source)) return imports + "\n" + prelude + output;
  const named = [...exports]
    .filter((value) => value !== "default" && /^[A-Za-z_$][\w$]*$/.test(value))
    .map((value) => `export const ${value}=module.exports[${JSON.stringify(value)}];`)
    .join("\n");
  return (
    imports +
    "\n" +
    prelude +
    "(function(module,exports,require){\n" +
    output +
    "\n})(module,exports,require);\nexport default module.exports;\n" +
    named
  );
}

export function compileSources(
  files: Record<string, string>,
  owner: string,
  system = false,
  typesOnly = false,
  inspectTargets = false,
) {
  if (inspectTargets) {
    const inputs = Object.entries(files);
    if (inputs.length !== 1) throw Error("Choose one mixin target script");
    return mixinTargets(inputs[0]![0], inputs[0]![1]);
  }
  const hooks = new Map<string, string>();
  files = weave(files, hooks);
  const bindings = sdkBindings(files, owner, hooks);
  setSources(files);
  if (typesOnly) {
    const files: Record<string, string> = Object.create(null);
    inspectComponents("/mod", owner, files, bindings.published);
    return files;
  }
  const definitions = inspectComponents("/mod", owner, undefined, bindings.published);
  const modules: Record<string, string> = Object.create(null);
  for (const [name, text] of Object.entries(files)) {
    if (name.endsWith(".json")) {
      modules[name] = "export default " + JSON.stringify(JSON.parse(text));
      continue;
    }
    const result = ts.transpileModule(text, {
      fileName: name,
      reportDiagnostics: true,
      compilerOptions: {
        target: ts.ScriptTarget.ES2022,
        module: ts.ModuleKind.ESNext,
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
    const key = sdkName(name) ?? name;
    modules[key] =
      commonJs(text, key, result.outputText, bindings) + "\n//# sourceURL=" + owner + "://" + key;
  }
  if (system) {
    // The JSC C API has no public module loader. Lower the normalized ESM
    // (including JSON and CommonJS adapters) into explicit dependency records.
    for (const [name, source] of Object.entries(modules)) {
      modules[name] = ts.transpileModule(source, {
        fileName: "module.ts",
        compilerOptions: {
          target: ts.ScriptTarget.ES2022,
          module: ts.ModuleKind.System,
          moduleDetection: ts.ModuleDetectionKind.Force,
          verbatimModuleSyntax: true,
        },
      }).outputText;
    }
  }
  // Compiled component metadata retains the native scene schema. Only descriptor
  // keys change spelling. Authored field names and default values are opaque.
  const nativeDefinitions = definitions.map((definition) => ({
    ...definition,
    fields: definition.fields.map((field) => ({ ...field, schema: hostOptions(field.schema) })),
  }));
  return { definitions: nativeDefinitions, modules, sdk_imports: bindings.imports };
}
(globalThis as any).__compileSources = compileSources;
