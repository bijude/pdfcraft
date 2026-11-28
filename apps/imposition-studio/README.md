# Imposition Studio

A small standalone window app that lays a PDF out on press sheets: a folded booklet, pages in order across the sheet, cut and stack, or one page repeated, with crop and fold marks, gap, bleed and creep.

```
cargo run -p imposition-studio -- optional-file.pdf
```

Open a PDF (or give one on the command line), change the settings on the left and the sheets are redrawn on the right. Save writes the sheets as a new PDF; the original is never changed. It uses the same engine (`pdfcraft-prepress`) as Print production ▸ Impose for press in PdfCraft and the `doc_impose` tool.
