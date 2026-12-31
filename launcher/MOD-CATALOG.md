# Mod catalogs

Tequila comes without mod sources and without mods. Players add the sources they want under
**Marketplace → Manage sources**, by their address. Only where the launcher itself is in Simplified
or Traditional Chinese is one source there from the start, a Chinese players' community. It can be switched
off or removed like any other and does not come back.

A mod catalog is the best kind of source: one JSON file that lists mods. Anyone can write one
and put it on any web server that answers over `https://`. `mod-catalog.schema.json` beside
this file checks it.

```json
{
  "name": "Example catalog",
  "mods": [
    {
      "id": "beach-camp",
      "title": "Beach Camp",
      "author": "Someone",
      "version": "1.1.0",
      "summary": "Put up a tent anywhere on the coast.",
      "description": "Put up a tent, light a fire and sleep until morning.",
      "categories": ["Scripts"],
      "tags": ["camping", "coast"],
      "requires": ["A script loader"],
      "thumbnails": ["img/camp-small.webp"],
      "screenshots": ["img/camp-1.webp", "img/camp-2.webp"],
      "license": "MIT",
      "homepage": "https://example.com/beach-camp",
      "updated_at": "2026-12-20",
      "download_url": "files/beach-camp-1.1.0.zip",
      "sha256": "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
      "versions": [
        {
          "version": "1.1.0",
          "download_url": "files/beach-camp-1.1.0.zip",
          "sha256": "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
          "size": 18685,
          "updated_at": "2026-12-20",
          "changelog": "The fire gives light."
        },
        {
          "version": "1.0.0",
          "download_url": "files/beach-camp-1.0.0.zip",
          "sha256": "60303ae22b998861bce3b28f33eec1be758a213c86c93c076dbe9f558c11c752",
          "updated_at": "2026-12-01",
          "changelog": "First version."
        }
      ]
    },
    {
      "id": "night-drive",
      "title": "Night Drive",
      "author": "Someone else",
      "version": "0.3",
      "homepage": "https://example.com/night-drive",
      "file_name": "night-drive.zip",
      "sha256": "fd61a03af4f77d870fc21e05e7e80678095c92d808cfb3b5c279ee04c74aca13"
    }
  ]
}
```

## Fields

Only `id` and `title` are required. Addresses may be relative to the catalog.

| Field | What it is |
|---|---|
| `id` | Tells the mod apart in this catalog. It must never change, or installed copies get no updates. |
| `title`, `author`, `summary`, `license` | Text. |
| `description`, `changelog` | Text or HTML. Only text tags are kept: no links, pictures or styles. |
| `version` | Compared by its numbers: `1.10` is newer than `1.9`, and `1.0-beta` older than `1.0`. |
| `categories`, `tags` | Lists of text, to filter by. |
| `requires` | A list of what the mod needs, such as a mod loader. It is shown to the player. |
| `thumbnails`, `screenshots` | PNG, JPEG, GIF, WebP or AVIF, up to 8 MB each. |
| `homepage` | The mod's own page. |
| `updated_at` | `2026-12-20`, or with a time. |
| `download_url` | The file itself: a `.zip`, `.7z`, `.asi`, `.dll`, `.luau` or `.lua`. |
| `sha256` | The file's SHA-256. A file with another one is never installed. Please always give it. |
| `file_name`, `size` | The file's name, and its size in bytes. |
| `downloads`, `rating` | Numbers; the rating is from 0 to 10. |
| `adult` | `true` hides the pictures. |
| `versions` | All versions, each with `version`, `download_url`, `sha256`, `size`, `updated_at` and `changelog`. With `variant`, files of the same version for different loaders are told apart. |

`next` beside `mods` is the address of the next part of a long catalog.

A mod without a `download_url` but with a `homepage` and a `sha256` is downloaded by the player
in the browser; Tequila then finds the file in the Downloads folder and installs it.

A web page tells Tequila about its catalog like this:

```html
<link rel="alternate" type="application/json" href="/mods/catalog.json">
```

## What an archive looks like

Everything is installed beside `tequila.exe`, never in the game folder.

- `.dll` and `.asi` mods, with what they need beside them, go to `mods\`.
- The folders `scripts\`, `plugins\` and `packages\` go beside `tequila.exe`, where mod loaders read them.
- A single `.luau` or `.lua` file goes to `scripts\`.

Programs and installers in an archive are skipped.

## Other sources

Tequila also reads the releases of a GitHub repository, WordPress sites, RSS and Atom feeds, and
web pages that list mods. It asks under the name `TequilaLauncher`, slowly, and follows the
site's `robots.txt`. A download that a site only gives to people in a browser is left to the
player.
