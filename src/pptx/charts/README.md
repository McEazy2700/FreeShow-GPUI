# PowerPoint charts

## Importing

Choose **File → Import shows…** and select a PowerPoint presentation. Bar, column, line, pie and doughnut charts with cached data become editable native charts. Use the slide editor to select a chart and edit its categories, values, colors or hole size.

The importer reads categories, numeric points, series names, titles, explicit point colors and simple percentage formats from local chart XML. It uses the recorded point indexes even if the XML stores points out of order. If the presentation was linked to a spreadsheet, refresh the chart in PowerPoint and save the file before importing. FreeShow never opens an embedded or linked workbook to fill a missing cache. It does not evaluate spreadsheet formulas, fetch external links or run macros.

Each native chart has one data series. Multiple series appear as separate named charts within the original chart area. Chart titles are separate text boxes. Horizontal bars, 3D effects, stacked layouts, theme colors and axis formatting can look different. Review the conversion warnings and presentation before taking it live. Braces in imported labels become full-width characters so they cannot substitute live fields.

Up to eight series per chart and 256 points per series are supported. A cell can use up to 2 KiB and the native series grid up to 64 KiB. Charts with more than eight series are skipped. Missing numeric points, repeated point indexes, invalid numbers and mismatched category counts cause that series to be omitted. Missing values are never converted to zero. Missing or unsupported charts are reported in the import summary.

## Exporting

Choose **File → Export PowerPoint…**. Static charts are written as native PowerPoint chart objects. Each includes a new two-column worksheet so **Chart Design → Edit Data** can change the displayed categories and values. Repeated slides get independent charts. An exported chart cannot update its original spreadsheet.

Sheet cells contain only label text, a series caption and numeric values. Labels beginning with a formula character remain literal text. Auxiliary chart columns, original workbooks, source formulas, filenames, linked data and speaker notes are excluded. Check the actual labels before sharing.

A series of percentages exports as fractions with percentage formatting. If numbers and percentages are mixed, the exporter uses the displayed numeric magnitudes and warns about number formatting. Doughnut sizes are limited to 10–90% in PowerPoint. Review negative pie values because applications display them differently. Charts containing dynamic fields or invalid values are omitted with a warning. An export supports up to 1,000 charts subject to the [presentation limits](../export/README.md).

## Test data

Run `cargo test text::pptx::charts` for synthetic cache, chart conversion, workbook and data privacy checks. To open the test presentation independently, set `FREESHOW_CHART_FIXTURE` to an unused absolute path ending in `.pptx` before running `editable_chart_interoperability_fixture`. The four slides cover columns, percentages on a line, pie and doughnut.
