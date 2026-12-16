// Switches between the files of a paste without reloading the page. Once the
// page has loaded, the pages of small files are fetched ahead of time, and
// other files' pages when the pointer or focus reaches their tab. A clicked
// tab's main element replaces the shown one. Without this script the tabs are
// plain links.

const TAB = "[data-file-tabs] a";

// Total size of the files fetched ahead of time, so that a paste of large
// files is not downloaded whole.
const PREFETCH_BYTES = 1 << 20;

// Pages by address without fragment, as promises of { main, title }. Pastes
// do not change, so a page is fetched at most once.
const pages = new Map();
let shown = pageKey(location.href);
let latest = 0;

function pageKey(address) {
  const url = new URL(address);
  url.hash = "";
  return url.href;
}

function load(key) {
  let page = pages.get(key);
  if (!page) {
    page = fetch(key).then(async (response) => {
      if (!response.ok) {
        throw new Error(`${response.status} from ${key}`);
      }
      const next = new DOMParser().parseFromString(await response.text(), "text/html");
      const main = next.querySelector("main");
      if (!main) {
        throw new Error(`no main element in ${key}`);
      }
      return { main, title: next.title };
    });
    // A failed page is fetched again the next time it is wanted.
    page.catch(() => pages.delete(key));
    pages.set(key, page);
  }
  return page;
}

function clearBusy(main) {
  for (const element of [main, ...main.querySelectorAll("[aria-busy]")]) {
    element.removeAttribute("aria-busy");
  }
}

// `tab` is the clicked tab, or null for a history step.
async function show(key, tab) {
  const request = ++latest;
  // Styled as loading, with only the latest clicked tab marked. A page that
  // is already loaded replaces it before the next paint.
  const current = document.querySelector("main");
  clearBusy(current);
  current.setAttribute("aria-busy", "true");
  tab?.setAttribute("aria-busy", "true");

  const page = await load(key).catch(() => null);
  // A later click or history step supersedes this one.
  if (request !== latest) {
    return;
  }
  if (!page) {
    location.assign(key);
    return;
  }

  // The main element is kept for when its file is shown again.
  clearBusy(current);
  current.replaceWith(page.main);
  document.title = page.title;
  shown = key;
  if (tab) {
    history.pushState(null, "", key);
    // The clicked tab left the document with the old main element.
    page.main.querySelector("[data-file-tabs] [aria-current]")?.focus({ preventScroll: true });
  } else if (location.hash) {
    document.getElementById(decodeURIComponent(location.hash.slice(1)))?.scrollIntoView();
  }
}

function tabOf(event) {
  return event.target instanceof Element ? event.target.closest(TAB) : null;
}

function prefetch(event) {
  const tab = tabOf(event);
  if (tab) {
    load(pageKey(tab.href));
  }
}

async function prefetchSmallFiles() {
  let budget = PREFETCH_BYTES;
  for (const tab of document.querySelectorAll(TAB)) {
    const bytes = Number(tab.dataset.bytes);
    if (bytes <= budget) {
      budget -= bytes;
      await load(pageKey(tab.href)).catch(() => {});
    }
  }
}

const main = document.querySelector("main");
if (main && document.querySelector(TAB)) {
  pages.set(shown, Promise.resolve({ main, title: document.title }));

  document.addEventListener("pointerover", prefetch);
  document.addEventListener("focusin", prefetch);
  document.addEventListener("click", (event) => {
    const tab = tabOf(event);
    if (!tab || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
      return;
    }
    event.preventDefault();
    show(pageKey(tab.href), tab);
  });
  // Steps between fragments of one page need no fetch.
  window.addEventListener("popstate", () => {
    const key = pageKey(location.href);
    if (key !== shown) {
      show(key, null);
    }
  });

  if (!navigator.connection?.saveData) {
    addEventListener("load", () => setTimeout(prefetchSmallFiles), { once: true });
  }
}
