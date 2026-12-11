// Loads the web fonts without blocking first paint and without an inline
// onload= handler, so the page CSP needs no 'unsafe-inline' for scripts.
const href = "https://fonts.googleapis.com/css2?family=Fredoka:wght@500;600;700&family=Noto+Sans+JP:wght@500;700&display=swap";
const link = document.createElement("link");
link.rel = "stylesheet";
link.href = href;
document.head.append(link);
