// Switches between the files of a paste without reloading the page. A file's
// page is fetched when the pointer or focus reaches its tab, and its main
// element replaces the shown one when the tab is clicked. Without this script
// the tabs are plain links.

const TAB = "[data-file-tabs] a";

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

async function show(key, fromClick) {
  const request = ++latest;
  const page = await load(key).catch(() => null);
  // A later click or history step supersedes this one.
  if (request !== latest) {
    return;
  }
  if (!page) {
    location.assign(key);
    return;
  }

  document.querySelector("main").replaceWith(page.main);
  document.title = page.title;
  shown = key;
  if (fromClick) {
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
    show(pageKey(tab.href), true);
  });
  // Steps between fragments of one page need no fetch.
  window.addEventListener("popstate", () => {
    const key = pageKey(location.href);
    if (key !== shown) {
      show(key, false);
    }
  });
}
