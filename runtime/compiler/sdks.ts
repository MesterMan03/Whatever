import ts from "typescript";

const directory = "__whatever_sdks__/";
const metadata = directory + "imports.json";
const prefix = "@mods/";
type Scopes = Record<string, string[]>;

export function sdkPath(specifier: string): string | undefined {
  if (/^@mods\/[a-z0-9_-]+$/.test(specifier))
    return directory + specifier.slice(prefix.length) + ".ts";
}

export function sdkName(path: string): string | undefined {
  if (path.startsWith(directory) && path.endsWith(".ts"))
    return prefix + path.slice(directory.length, -3);
}

// A mixin lives beside the target but has its author's SDK dependencies.
// Each imported SDK can in turn use its provider's own declared dependencies.
export function sdkBindings(
  files: Record<string, string>,
  owner: string,
  hooks: Map<string, string>,
) {
  const { scopes, published }: { scopes: Scopes; published?: string } = Object.hasOwn(
    files,
    metadata,
  )
    ? JSON.parse(files[metadata]!)
    : { scopes: {} };
  delete files[metadata];
  const imports: Scopes = Object.create(null);
  const scope = (id: string) => (Object.hasOwn(scopes, id) ? scopes[id]! : []);
  if (scope(owner).length) imports[""] = scope(owner);
  for (const [module, id] of hooks) imports[module] = scope(id);
  for (const path of Object.keys(files)) {
    const name = sdkName(path);
    if (name) imports[name] = scope(name.slice(prefix.length));
  }
  return { imports, published };
}

export function checkImport(node: ts.Node, module: string, imports: Scopes, published?: string) {
  let specifier: ts.Node | undefined;
  if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node))
    specifier = node.moduleSpecifier;
  else if (ts.isExternalModuleReference(node)) specifier = node.expression;
  else if (ts.isImportTypeNode(node) && ts.isLiteralTypeNode(node.argument))
    specifier = node.argument.literal;
  else if (
    ts.isCallExpression(node) &&
    (node.expression.kind === ts.SyntaxKind.ImportKeyword ||
      (ts.isIdentifier(node.expression) && node.expression.text === "require"))
  )
    specifier = node.arguments[0];
  if (!specifier || !ts.isStringLiteralLike(specifier)) return;
  const name = specifier.text;
  if (name.startsWith(prefix)) {
    if (!sdkPath(name) || !(imports[module] ?? imports[""])?.includes(name)) {
      throw Error(
        `${module}: SDK '${name}' is unavailable. Declare a direct dependency under [dependencies] and check the provider's [script].sdk.`,
      );
    }
  } else if (
    (module === published || module.startsWith(prefix)) &&
    name !== "@whatever-engine/api"
  ) {
    throw Error(
      `${module}: SDKs are single files. Import @whatever-engine/api or a dependency SDK instead of '${name}'.`,
    );
  }
}
