// Switches between the files of a paste without reloading the page. Once the
// page has loaded, the pages of small files are fetched ahead of time, and
// other files' pages when the pointer or focus reaches their link. A clicked
// link's main element replaces the shown one. Without this script the file
// tabs and the file tree are plain links.
//
// It also puts the reader's local time in the tooltip of each time on the
// page, which the server writes in UTC.

const FILE_LINK = "[data-files] a";

const LOCAL_TIME = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "long" });

// Total size and number of the files fetched ahead of time, so that a paste
// of large or many files is not downloaded whole.
const PREFETCH_BYTES = 1 << 20;
const PREFETCH_PAGES = 20;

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
      localizeTimes(main);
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

function localizeTimes(root) {
  for (const time of root.querySelectorAll("time[datetime]")) {
    time.title = LOCAL_TIME.format(new Date(time.dateTime));
  }
}

// `link` is the clicked file link, or null for a history step.
async function show(key, link) {
  const request = ++latest;
  // Styled as loading, with only the latest clicked link marked. A page that
  // is already loaded replaces it before the next paint.
  const current = document.querySelector("main");
  clearBusy(current);
  current.setAttribute("aria-busy", "true");
  link?.setAttribute("aria-busy", "true");

  const page = await load(key).catch(() => null);
  // A later click or history step supersedes this one.
  if (request !== latest) {
    return;
  }
  if (!page) {
    location.assign(key);
    return;
  }

  // The main element is kept for when its file is shown again. The list of
  // files stays scrolled where it was.
  const files = current.querySelector("[data-files]");
  const scroll = files && { top: files.scrollTop, left: files.scrollLeft };
  clearBusy(current);
  current.replaceWith(page.main);
  document.title = page.title;
  shown = key;
  const nextFiles = page.main.querySelector("[data-files]");
  if (scroll && nextFiles) {
    nextFiles.scrollTo(scroll);
  }

  if (link) {
    history.pushState(null, "", key);
    // The clicked link left the document with the old main element.
    nextFiles?.querySelector("[aria-current]")?.focus({ preventScroll: true });
    // From far down a long file, the next one is shown from its start.
    const content = page.main.querySelector("[data-file-content]");
    if (content && content.getBoundingClientRect().top < 0) {
      content.scrollIntoView();
    }
  } else if (location.hash) {
    document.getElementById(decodeURIComponent(location.hash.slice(1)))?.scrollIntoView();
  }
}

function linkOf(event) {
  return event.target instanceof Element ? event.target.closest(FILE_LINK) : null;
}

function prefetch(event) {
  const link = linkOf(event);
  if (link) {
    load(pageKey(link.href));
  }
}

async function prefetchSmallFiles() {
  let bytes = PREFETCH_BYTES;
  let count = PREFETCH_PAGES;
  for (const link of document.querySelectorAll(FILE_LINK)) {
    const size = Number(link.dataset.bytes);
    if (count === 0) {
      return;
    }
    if (size <= bytes) {
      bytes -= size;
      count -= 1;
      await load(pageKey(link.href)).catch(() => {});
    }
  }
}

localizeTimes(document);

const main = document.querySelector("main");
if (main && document.querySelector(FILE_LINK)) {
  pages.set(shown, Promise.resolve({ main, title: document.title }));

  document.addEventListener("pointerover", prefetch);
  document.addEventListener("focusin", prefetch);
  document.addEventListener("click", (event) => {
    const link = linkOf(event);
    if (!link || event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) {
      return;
    }
    event.preventDefault();
    show(pageKey(link.href), link);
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
