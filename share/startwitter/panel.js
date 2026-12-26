(() => {
  const panel = document.createElement("div");
  panel.id = "star-twitter";
  document.documentElement.append(panel);
  new MutationObserver(() => {
    if (!panel.isConnected) document.documentElement.append(panel);
  }).observe(document.documentElement, {childList: true});
  const root = panel.attachShadow({mode: "closed"});
  function add(parent, tag, text = "", attrs = {}) {
    const el = document.createElement(tag);
    el.textContent = text;
    for (const [key, value] of Object.entries(attrs)) el.setAttribute(key, value);
    parent.append(el);
    return el;
  }
  function icon(parent, path) {
    const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    svg.setAttribute("viewBox", "0 0 20 20");
    svg.setAttribute("aria-hidden", "true");
    const shape = document.createElementNS(svg.namespaceURI, "path");
    shape.setAttribute("d", path);
    svg.append(shape);
    parent.append(svg);
  }
  add(root, "style", `
      * {box-sizing:border-box}
      header,nav {display:flex;align-items:center;color:#e6e9ed;font:500 13px/18px "IBM Plex Sans",sans-serif}
      header {height:32px;background:#25292d;box-shadow:inset 0 1px #373e44}
      strong {margin:0 12px;font:bold 12px/16px "IBM Plex Mono",monospace;letter-spacing:1.5px}
      span {color:#c8afff}
      i {flex:1;height:12px;background:radial-gradient(#555c63 .8px,transparent 1px) 0 0/4px 4px}
      nav {height:40px;background:#1e2124;box-shadow:inset 0 -1px #373e44;display:grid;grid-template-columns:repeat(4,1fr) 1.2fr 1fr}
      a,button {display:grid;place-items:center;color:#a0acb6;text-decoration:none;cursor:pointer;
        border:none;background:none;font:inherit;height:100%;padding:0 8px;white-space:nowrap}
      button {width:32px}
      .row-toggle[aria-expanded="true"] {color:#c8afff}
      svg {display:block;width:16px;height:16px;fill:none;stroke:currentColor;stroke-width:1.6;stroke-linejoin:round;stroke-linecap:round}
      header>svg {margin-left:12px;stroke-width:1.4}
      header a {min-width:62px}
      header a {font:600 12px/16px "IBM Plex Sans",sans-serif;color:#c8afff}
      header a[aria-current] {color:#97e4d3;box-shadow:inset 0 -2px #97e4d3}
      @media(max-width:400px){header strong {letter-spacing:0;margin:0 5px}header button {width:26px}}
      a:hover,button:hover {background:#373e44;color:white}
      a[aria-current] {color:#c8afff;background:#272634;box-shadow:inset 0 -2px #c8afff}
      input {width:100%;min-width:0;background:#141618;color:white;border:1px solid #373e44;
        height:28px;padding:0 8px;font:inherit;border-radius:0}
      form {min-width:65px;margin:0 5px}
      :focus-visible {outline:1px solid #c8afff;outline-offset:-1px}
      a:last-child {color:#97e4d3}
      @media(max-width:480px){nav {grid-template-columns:repeat(3,1fr) 1.2fr 1fr} nav a {padding:0 4px;font-size:12px} nav a[href="/i/bookmarks"] {display:none}}
`);
  const header = add(root, "header");
  icon(header, "M3 3H7L17 17H13ZM16.5 3L11 9M9 11L3.5 17");
  const brand = add(header, "strong", "STAR/");
  add(brand, "span", "TWITTER");
  add(header, "i");
  // These are regular X searches. They do not follow or post on anyone's behalf.
  const feeds = {
    Agents: ["theo", "bcherny", "mitchellh", "badlogicgames", "steipete", "simonw", "embirico"],
    Hockey: ["FriedgeHNIC", "reporterchris", "JhanHky", "DimFilipovic", "JFreshHockey", "MoneyPuckdotcom"],
  };
  for (const [name, handles] of Object.entries(feeds)) {
    const authors = handles.map(handle => "from:" + handle).join(" OR ");
    const q = "(" + authors + ") -filter:replies -filter:retweets";
    add(header, "a", name, {
      href: "/search?" + new URLSearchParams({q, f: "live"}),
      title: handles.map(handle => "@" + handle).join(", "),
    });
  }
  const toggle = add(header, "button", "", {class: "row-toggle"});
  icon(toggle, "M2 3H18V17H2ZM2 8H18");
  function setRow(visible) {
    document.documentElement.dataset.starNavigation = visible ? "open" : "closed";
    toggle.title = visible ? "Hide X shortcuts" : "Show X shortcuts";
    toggle.setAttribute("aria-label", toggle.title);
    toggle.setAttribute("aria-expanded", String(visible));
  }
  setRow(localStorage.getItem("star-twitter-shortcuts") === "open");
  toggle.onclick = () => {
    setRow(toggle.getAttribute("aria-expanded") !== "true");
    localStorage.setItem("star-twitter-shortcuts", document.documentElement.dataset.starNavigation);
  };
  for (const [title, path] of [
    ["Back", "M16 10H4M9 5L4 10L9 15"],
    ["Forward", "M4 10H16M11 5L16 10L11 15"],
    ["Refresh", "M16 8A6.3 6.3 0 1 0 16 12M16 3V8H11"],
  ]) {
    icon(add(header, "button", "", {title, "aria-label": title}), path);
  }
  const nav = add(root, "nav");
  for (const [name, href] of [["Home", "/home"], ["Explore", "/explore"],
      ["Alerts", "/notifications"], ["Bookmarks", "/i/bookmarks"]]) {
    add(nav, "a", name, {href});
  }
  const form = add(nav, "form", "", {action: "/search"});
  add(form, "input", "", {type: "search", name: "q", placeholder: "Search X",
    "aria-label": "Search X", required: ""});
  add(nav, "a", "+ Post", {href: "/compose/post"});
  const [back, forward, refresh] = root.querySelectorAll("button:not(.row-toggle)");
  back.onclick = () => history.back();
  forward.onclick = () => history.forward();
  refresh.onclick = () => location.reload();
  const update = () => {
    for (const a of root.querySelectorAll("a")) {
      const query = new URL(a.href).searchParams.get("q");
      const selected = location.pathname === a.pathname &&
        (!query || new URLSearchParams(location.search).get("q") === query);
      a.toggleAttribute("aria-current", selected);
    }
  };
  update();
  window.navigation?.addEventListener("currententrychange", update);
})();

// X may show a navigation badge without a numeric page title. Look only at
// the inbox and notifications controls, even when the shortcuts are collapsed.
(() => {
  const navigation = 'a[data-testid="AppTabBar_DirectMessage_Link"], a[data-testid="AppTabBar_Notifications_Link"], header nav a:is([href="/messages"], [href="/i/chat"], [href="/notifications"])';
  let pending = false;
  function update() {
    pending = false;
    const title = document.title.replace(/^• /, "");
    const dot = !/^\(\d+\+?\)/.test(title) && [...document.querySelectorAll(navigation)].some(link =>
      /\b[1-9]\d*\+? (?:unread|new)\b/i.test(link.getAttribute("aria-label") || "") ||
      [...link.querySelectorAll("span")].some(n => /^[1-9]\d*\+?$/.test(n.textContent.trim())));
    const next = dot ? "• " + (title || "X") : title;
    if (document.title !== next) document.title = next;
  }
  function schedule() {
    if (pending) return;
    pending = true;
    setTimeout(update, 150);
  }
  new MutationObserver(schedule).observe(document.documentElement, {
    childList: true, subtree: true, attributeFilter: ["aria-label"],
  });
  update();
})();
