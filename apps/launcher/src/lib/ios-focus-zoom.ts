/** iOS zooms the page when a field with text under 16 px gets focus, and the app has no
 *  way to zoom back out. `maximum-scale=1` stops that. iOS only: other browsers would
 *  also lose pinch zoom, which Safari on iOS keeps. */
export function preventIosFocusZoom() {
  if (!CSS.supports("-webkit-touch-callout", "none")) return;
  const viewport = document.querySelector<HTMLMetaElement>('meta[name="viewport"]');
  if (viewport && !viewport.content.includes("maximum-scale")) viewport.content += ", maximum-scale=1.0";
}
