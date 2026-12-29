# Templates

Each folder here holds the files of one built-in template. The table in [`src/templates.rs`](../src/templates.rs) gives its name, its description and its files, and builds them into the app.

The `welcome` template is the first-run tour. It opens on first launch, when there are no recent projects, and from **Help > Welcome**. The gallery does not list it.

## License

Every built-in template is dedicated to the public domain under [CC0 1.0](LICENSE). A project made from one belongs to its author, with no credit or notice required. Each template's main file starts with a two-line CC0 header so this travels with the copy.

This covers the template files only. The rest of Maleficium is AGPL-3.0, except [embed-runtime/](../../../embed-runtime/README.md), which is MIT-0.

The classes, packages and fonts a template loads are not shipped with Maleficium. They are among the TeX files that the first compile downloads, each under its own licence. Loading a class or package puts no terms on the document that uses it.

A template adapted from outside work names its source in the header of its main file. Only adapt work whose licence allows release under CC0.

## Shared files

A style file that several templates load is in `shared/`, and each new project gets its own copy.

A project made from a template also holds `maleficium-interactive.sty`: the app writes it from `embed-runtime/tex/`.

Every template gets `maleficium-footer.sty`, which draws the "Made with Maleficium" mark at the bottom right of each page. To remove the mark, delete the `\usepackage{maleficium-footer}` line from the project.

## Adding a built-in template

1. Create `<id>/` with the project files.
2. Add it to `TEMPLATES` in `src/templates.rs`, with the shared files it loads.
3. Start the main file with the same two-line CC0 header the others use, plus the source if the template is adapted.
4. Check it compiles in the app.
