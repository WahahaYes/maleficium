// Generated from src-tauri/core (maleficium-core). Do not edit: change the Rust types, then run MALEFICIUM_WRITE_TS=1 cargo test

export type Author = { name: string, affiliations?: Array<string>, };

export type BundleManifest = { format: Format, formatVersion: 2, generator: Generator, source: Source, profile: BundleProfile, paper: Paper, pdf: Pdf, theme: ThemeRecord, 
/**
 * In document order.
 */
widgets: Array<WidgetRecord>, };

export type BundleProfile = "folder" | "single-file";

export type ColorMode = "light" | "dark";

export type Contents = "left" | "margin" | "top" | "inline" | "off";

export type Format = "maleficium-paper-bundle";

export type Generator = { name: GeneratorName, version: string, };

export type GeneratorName = "maleficium";

export type Measure = "narrow" | "default" | "wide" | "full";

export type Paper = { title: string, authors: Array<Author>, abstract?: string, reader: ReaderRecord, };

export type Pdf = { 
/**
 * `paper.pdf` beside a folder's page; null in a single file, which
 * carries the PDF only in `#pdf-link`, when `paper.reader.pdfLink` is
 * not off.
 */
path: string | null, sha256: string, bytes: number, pages: number, };

export type PdfLink = "off" | "top" | "end";

export type ReaderRecord = { contents: Contents, measure: Measure, pdfLink: PdfLink, };

export type Source = { 
/**
 * `sha256:<hex>` over the project's source files (those a source zip
 * holds: no hidden names or compile outputs), each as
 * `<path>\0<sha256 hex>\n` with `/` separators in path order, then
 * `profile\0<profile>\nmain\0<main_rel>\n`: a host compares it to tell
 * whether a frozen export still matches its source.
 */
digest: string, };

export type ThemeRecord = { id: string, contractVersion: number, };

export type WidgetRecord = { id: string, 
/**
 * Its folder, from the project root. The page is `<folder>/index.html`, a
 * file of a folder bundle and a document of a single file.
 */
folder: string, 
/**
 * Its options, percent-encoded as `name=value&...`: the fragment of its
 * page's address.
 */
fragment?: string, 
/**
 * The LaTeX `\label` of the enclosing float.
 */
label?: string, 
/**
 * The float's number as the PDF renders it (`3`, `3b`).
 */
figure?: string, 
/**
 * The text alternative, empty when the author gave none.
 */
alt: string, };
