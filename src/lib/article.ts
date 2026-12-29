// article.ts — what the Article tab's frame may do.
//
// Neither the page nor a widget in it can call an app command:
// - The frame has no origin, and Tauri refuses an `ipc:` request without one.
// - On Linux and macOS a frame never holds the invoke key, which Tauri asks of
//   every call.
// - On Windows a frame does hold it, but the messages a frame posts are not
//   delivered to the app.

/**
 * The article frame's sandbox: what the page's widgets may do in an export
 * (reader.js), as a frame gets nothing its parent lacks. Never
 * allow-same-origin: Tauri takes the article scheme's origin for the app's own.
 */
export const ARTICLE_SANDBOX =
  'allow-scripts allow-popups allow-popups-to-escape-sandbox allow-downloads allow-forms allow-modals allow-pointer-lock';
