# Website metadata `project/site.meta.json` (version 1)

Titles, descriptions and preview images of a website. The agency writes the file and decides
which pages it lists; the customer changes the values in the Website Manager ("Titles &
descriptions"); the website's layout reads the file when it is built. Changes therefore show on
the website after a rebuild.

```json
{
  "format_version": 1,
  "site": {
    "title": "Café Glückseelig – Kaffee & Kuchen in Stuttgart",
    "description": "Hausgemachte Kuchen, fair gehandelter Kaffee und ein Mittagstisch.",
    "image": "images/og-cafe.jpg"
  },
  "pages": {
    "/": { "label": "Startseite" },
    "/speisekarte/": {
      "label": "Speisekarte",
      "title": "Speisekarte – Café Glückseelig",
      "description": "Kuchen, Frühstück und Mittagstisch mit Preisen."
    }
  }
}
```

| Key | Required | Meaning |
|---|---|---|
| `format_version` | yes | `1`; other versions are refused (the file stays untouched) |
| `site` | no | values for the whole site; pages without own values use them |
| `pages` | no | page path (as in the URL, with trailing `/`) → values of that page, in display order |
| `label` | no | name of the page in the form; set by the agency, not editable (default: the path) |
| `title` | no | title for the browser tab and search results; at most 120 characters, search engines show about 60 |
| `description` | no | description for search results and link previews; at most 400 characters, search engines show about 160 |
| `image` | no | preview image, path relative to `project/public/`; JPG, PNG or WebP, must exist |

## Rules for writing

* One change writes exactly one field; every other key, also unknown ones, and the order of the
  file stay as they are. An empty value removes the field.
* A file that is not valid JSON, has another `format_version` or a wrong structure is never
  written; the form shows that it cannot be read.
* The file is written to `site.meta.json.tmp` and then renamed, so it is never half written.
* Customers cannot add or remove pages; that is up to the agency.

## Package update

The file belongs to the project sources (`project/`), so the agency includes it in
`website-manager.config.json`. When a new package arrives and the customer had changed the file
of the previous version, the Website Manager lists every field whose value differs between the
customer's file and the new one (for the pages both list) and asks per field which value applies;
by default the customer's. Pages the new package no longer lists are dropped.

## Reading in the website (example for Astro)

```astro
---
import meta from "../../site.meta.json";
const page = meta.pages?.[Astro.url.pathname] ?? {};
const title = page.title ?? meta.site?.title;
const description = page.description ?? meta.site?.description;
const image = page.image ?? meta.site?.image;
---
<title>{title}</title>
<meta name="description" content={description} />
{image && <meta property="og:image" content={new URL(image, Astro.site)} />}
```
