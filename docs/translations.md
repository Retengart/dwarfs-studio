# Translation workflow

DwarFS Studio uses one Weblate component for its window, controls and operation messages. The English Fluent catalog is the source. Translations are embedded at build time. The running application never connects to Weblate.

## Available languages

The language selector is at the bottom of the sidebar. Search by native name or code, for example `pt_BR` or `pt-BR`. An explicit choice is saved on this computer and overrides the system locale.

| Language | Native name | Code |
| --- | --- | --- |
| Arabic | العربية | `ar` |
| Chinese (Simplified) | 简体中文 | `zh-CN` |
| Czech | Čeština | `cs` |
| English | English | `en` |
| French | Français | `fr` |
| German | Deutsch | `de` |
| Hindi | हिन्दी | `hi` |
| Italian | Italiano | `it` |
| Japanese | 日本語 | `ja` |
| Polish | Polski | `pl` |
| Portuguese (Brazil) | Português (Brasil) | `pt-BR` |
| Russian | Русский | `ru` |
| Spanish | Español | `es` |
| Turkish | Türkçe | `tr` |
| Ukrainian | Українська | `uk` |

Install fonts that cover your script, such as Noto Sans Arabic, Noto Sans Devanagari or Noto Sans CJK. Arabic places the navigation sidebar on the right and the options panel on the left. The layout follows the selected interface language, including after a change in the language selector. File paths and command arguments keep their original spelling. External tools can still print diagnostics in English.

## Weblate configuration

| Setting | Value |
| --- | --- |
| Source language | English (en) |
| File format | Fluent file |
| File mask | `locales/*/messages.ftl` |
| Monolingual base language file | `locales/en/messages.ftl` |
| Template for new translations | Leave empty |

Use the Git repository containing Cargo.toml as the component repository. For a hosted service, publish the repository and configure its URL and branch first. Review changes in a branch before merging. See [Weblate Fluent documentation](https://docs.weblate.org/en/latest/formats/fluent.html).

## Translator notes

Keep identifiers stable. Use a single line of plain text for each label. For messages with a path, preserve `{ $path }` and move it as needed. Do not translate CLI names, extensions, attribute namespaces or glob patterns. Preserve the native name of each language in `language-name`.

Add a complete UTF-8 catalog at `locales/<language-tag>/messages.ftl`, for example `locales/pt_BR/messages.ftl`. Rebuild to include it automatically. Use a unique language tag and set `language-name` to the native name. The selector lists native names and enables search by name or code above six languages. System locale matching tries the full tag first, then its parents, then English. Portuguese falls back to Brazilian Portuguese. Bare `zh`, `zh-Hans` and `zh-SG` can use `zh-CN`. Explicit Traditional Chinese locales do not select Simplified Chinese automatically.

## Messages and checks

The English catalog defines the Rust API. Use lowercase ASCII identifiers with hyphen-separated words. A plain label becomes a Key, a message with `$path` becomes a PathKey and a numeric selector becomes a CountKey. The compiler rejects references to removed keys and incompatible argument types. Clippy treats unused generated variants as errors. Do not edit generated Rust files.

Use a Fluent selector for plural forms. For example, English has one and other categories. Russian uses one, few, many and other. A default branch is required. Keep the number visible in each branch. The current schema supports plain labels, path substitution and numeric selectors. Terms, attributes and mixed variable types require extending the schema before use.

```ftl
matching-lines = { $count ->
    [one] { $count } matching line
   *[other] { $count } matching lines
}
```

Run `mise run test:i18n` to validate catalogs, compare keys and variables, verify path substitution and exercise malformed-resource fallback. Run `mise run check` before merging. Check wording in the actual forms at 780 × 520 and 1120 × 744. Include both themes and long labels. Browser-based translation review cannot detect every layout problem.
