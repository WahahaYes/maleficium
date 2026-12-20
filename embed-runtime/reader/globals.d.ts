// What reader.js finds on its page: the exporter writes `__FOLDER__` as
// true or false, and a paper with live equations or document params
// carries embed-runtime/src/expr.ts as `mfwExpr`.
declare const __FOLDER__: boolean;
interface Window {
  mfwExpr?: typeof import('../src/expr');
}
