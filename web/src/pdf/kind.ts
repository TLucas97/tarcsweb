// show_image marks PDFs with kind; kept apart from the viewer so cards can check without loading PDF.js.
export const isPdf = (x: { path: string; kind?: string }) => x.kind === 'pdf';
