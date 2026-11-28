// Dev-only Babel pass for the Alt+click inspector (src/components/DevInspector.tsx).
// Stamps every DOM-level JSX element (<div>, <button>, <motion.div>, ...) with
// data-eim-src="app/src/components/X.tsx:LINE ComponentName" so a click in the
// running app can be traced straight back to the code. Never runs in builds.
import path from "node:path";

const repoRoot = path.resolve(process.cwd(), "..");

/** @param {{ types: import("@babel/core").types }} api */
export default function sourceTagPlugin({ types }) {
  return {
    name: "eim-source-tag",
    visitor: {
      JSXOpeningElement(p, state) {
        const file = state.filename;
        if (!file || file.includes("node_modules")) return;
        const name = p.node.name;
        // Host elements only: custom components may not forward data-* props.
        const isHost =
          (types.isJSXIdentifier(name) && /^[a-z]/.test(name.name)) ||
          (types.isJSXMemberExpression(name) &&
            types.isJSXIdentifier(name.object) &&
            name.object.name === "motion");
        if (!isHost) return;
        if (
          p.node.attributes.some(
            (a) => types.isJSXAttribute(a) && a.name.name === "data-eim-src",
          )
        )
          return;
        const line = p.node.loc?.start.line ?? 0;
        const rel = path.relative(repoRoot, file).replace(/\\/g, "/");
        const comp = enclosingComponent(p);
        const value = `${rel}:${line}${comp ? ` ${comp}` : ""}`;
        p.node.attributes.push(
          types.jsxAttribute(types.jsxIdentifier("data-eim-src"), types.stringLiteral(value)),
        );
      },
    },
  };
}

/** Nearest Capitalized function / const name above the element, if any. */
function enclosingComponent(p) {
  let fn = p.getFunctionParent();
  while (fn) {
    const node = fn.node;
    let name = node.id?.name;
    if (!name && fn.parentPath?.isVariableDeclarator()) name = fn.parentPath.node.id?.name;
    if (name && /^[A-Z]/.test(name)) return name;
    fn = fn.getFunctionParent();
  }
  return null;
}
