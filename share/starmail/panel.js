(() => {
'use strict';
const $ = id => document.getElementById(id);
const icons = {
  mail: 'M2 5h20v14H2z M2 6l10 8L22 6',
  search: 'M17.5 10a7.5 7.5 0 1 1-15 0 7.5 7.5 0 1 1 15 0M15.5 15.5L22 22',
  refresh: 'M21 5v6h-6M3 19v-6h6M4 8A9 9 0 0 1 21 11M3 13a9 9 0 0 0 17 3',
  write: 'M19 13v7H4V5h7M9 15l1-4L19 2l3 3-9 9z',
  inbox: 'M2 14L5 4h14l3 10v6H2zM2 14h6l2 3h4l2-3h6',
  imbox: 'M3 6h18v14H3zM3 6l9 7 9-7',
  feed: 'M3 4h18v16H3z M7 8h5v5H7zM15 8h3M15 12h3M7 16h11',
  paper: 'M5 3h14v18l-3.5-2-3.5 2-3.5-2L5 21zM9 8h6M9 12h4',
  later: 'M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0M12 6v6l4 2',
  aside: 'M6 3h12v18l-6-4-6 4z',
  screen: 'M12 2l9 4v5q0 7-9 11-9-4-9-11V6zM8 12l3 3 5-6',
  more: 'M5 12h.1M12 12h.1M19 12h.1',
  archive: 'M2 3h20v5H2zM4 8v13h16V8M9 12h6',
  starred: 'M12 2l3 6.6L22 10l-5 5.1 1.2 7L12 18.5 5.8 22 7 15.1 2 10l7-1.4z',
  reply: 'M10 5l-8 7 8 7v-4q8-1 12 5 0-11-12-11z',
  replyAll: 'M8 5l-7 7 7 7M14 5l-7 7 7 7v-4q6 0 9 5 0-10-9-11z',
  label: 'M3 4h11l7 8-7 8H3l6-8z',
  sent: 'M2 3l20 9-20 9 3-9zM5 12h17',
  send: 'M2 3l20 9-20 9 3-9zM5 12h17',
  close: 'M5 5l14 14M5 19L19 5',
  check: 'M3 12l6 6L21 5',
  back: 'M11 4l-8 8 8 8M3 12h18',
  minus: 'M5 12h14', plus: 'M5 12h14M12 5v14',
  download: 'M4 16v5h16v-5M12 2v13M7 10l5 5 5-5',
  quiet: 'M5 17h14M4 4l16 16M6 8q-1 5-3 9h12M9 5a6 6 0 0 1 9 5l1 4M10 20h4',
  image: 'M3 4h18v16H3zM3 17l6-6 4 4 3-3 5 5M15 8h1',
  all: 'M2 6h8l2 2h10v12H2z',
  read: 'M2 9l10-7 10 7v12H2zM2 9l10 6 10-6'
};
const icon = key => '<svg viewBox="0 0 24 24" aria-hidden="true"><path ' +
  (key === 'more' ? 'style="stroke-width:3.4" ' : '') + 'd="' + icons[key] + '"/></svg>';
const esc = s => String(s ?? '').replace(/[&<>"']/g, c =>
  ({'&':'&amp;', '<':'&lt;', '>':'&gt;', '"':'&quot;', "'":'&#39;'})[c]);
const button = (action, glyph, title, label = '', cls = '') =>
  '<button data-action="' + action + '" class="' + cls + '" title="' + esc(title) +
  '" aria-label="' + esc(title) + '">' + icon(glyph) + label + '</button>';
document.querySelectorAll('[data-icon]').forEach(el =>
  el.insertAdjacentHTML('afterbegin', icon(el.dataset.icon)));

let serial = 0, focusing = false;
const pending = new Map();
window.deliver = msg => {
  const waiter = pending.get(msg.id);
  if (!waiter) return;
  pending.delete(msg.id);
  if (msg.error) waiter.reject(new Error(msg.error));
  else waiter.resolve(msg.data);
};
function call(op, args = {}) {
  return new Promise((resolve, reject) => {
    const id = ++serial;
    pending.set(id, {resolve, reject});
    window.webkit.messageHandlers.mail.postMessage(JSON.stringify({id, op, ...args}));
  });
}

const names = {imbox:'Imbox', feed:'The Feed', paper:'Paper Trail', inbox:'Inbox', label:'Gmail labels',
  later:'Reply Later', aside:'Set Aside', screen:'The Screener', quiet:'Quiet senders',
  sent:'Sent', all:'All Mail', starred:'Starred', search:'Search results'};
const colors = {inbox:'blue', feed:'mint', paper:'sun', later:'lilac', aside:'pink'};
const routes = ['imbox', 'feed', 'paper', 'screen', 'quiet'];
let origin = null;
let account = '', box = 'inbox', query = '', page = 0, messages = [], conversation = [];
let library = {screen:false, later:0, aside:0, images:true}, more = false, active, mail, replyId;
let labels = [];
let listing = 0, reading = 0, timer, syncing = false, plain = false, images = false, zoom = 100;
const source = () => routes.includes(box) ? 'inbox' : box;
const status = (content, glyph = 'mail') => '<div class="empty ' + (glyph === 'refresh' ? 'loading' : '') +
  '">' + icon(glyph) + '<span>' + esc(content) + '</span></div>';
const tone = name => 'style="--tone:var(--' + colors[name] + ')"';
function notify(msg) {
  clearTimeout(timer);
  $('toast').textContent = msg;
  $('toast').hidden = false;
  timer = setTimeout(() => $('toast').hidden = true, 4200);
}
window.linkFailed = () => notify('Couldn’t open this link in the default application.');
const portraits = new Map(), logos = new Map();
function rememberAvatars(result) {
  for (const [address, source] of Object.entries(result.avatars || {})) {
    portraits.set(address, source);
  }
}
const customPhoto = m => portraits.get(m.address)?.startsWith('data:');
// Only resolve visible logos. Share in-flight requests and misses across rows.
const visibleLogos = new IntersectionObserver(entries => {
  for (const {target, isIntersecting} of entries) {
    if (!isIntersecting || !target.isConnected || !library.images) continue;
    visibleLogos.unobserve(target);
    const domain = target.dataset.domain;
    if (!logos.has(domain)) {
      if (logos.size >= 256) logos.delete(logos.keys().next().value);
      logos.set(domain, call('logo', {domain}));
    }
    logos.get(domain).then(src => {
      if (src && target.isConnected && library.images) target.src = src;
    });
  }
});
function watchLogos() {
  visibleLogos.disconnect();
  document.querySelectorAll('.avatar img[data-domain]:not([src])').forEach(img => visibleLogos.observe(img));
}
document.addEventListener('load', e => {
  if (e.target.matches?.('.avatar img') && e.target.naturalWidth) e.target.parentElement.classList.add('ready');
}, true);
function avatar(m) {
  const parts = m.name.split('@')[0].split(/\s+/);
  const initials = parts.slice(0,2).map(part => Array.from(part)[0]).join('').toUpperCase();
  const hue = [...m.address].reduce((acc,c) => (acc*31+c.codePointAt(0))%5,0);
  const source = portraits.get(m.address);
  const photo = customPhoto(m) ? source : m.face;
  const image = photo ? '<img alt="" src="' + esc(photo) + '">' :
    source && library.images && !focusing ? '<img alt="" class="logo" data-domain="' + esc(source) + '">' : '';
  return '<span class="avatar" aria-hidden="true" ' + tone(Object.keys(colors)[hue]) + '>' +
    '<span>' + esc(initials || '?') + '</span>' + image + '</span>';
}
function date(m, full = false) {
  if (!m.date) return '';
  const d = new Date(m.date * 1000), now = new Date();
  const time = {hour:'numeric', minute:'2-digit'}, day = {month:'short',day:'numeric'};
  if (now.getFullYear() !== d.getFullYear()) day.year = 'numeric';
  const opts = full ? {...day,...time} : d.toDateString() === now.toDateString() ? time : day;
  return esc(d.toLocaleString(undefined,opts));
}
function grouped() {
  const groups = new Map();
  for (const m of messages) {
    if (routes.includes(box) && m.route !== box) continue;
    const key = box === 'screen' ? m.address : m.thread;
    if (!groups.has(key)) groups.set(key, {...m, labels:[], count:0});
    const item = groups.get(key);
    for (const label of m.labels || []) if (!item.labels.includes(label)) item.labels.push(label);
    item.count++;
    item.unread ||= m.unread;
    item.starred ||= m.starred;
  }
  return [...groups.values()];
}
function labelColor(label) {
  if (label === 'Important') return 'sun';
  const index = [...label].reduce((n,c) => (n + c.codePointAt(0)) % 4, 0);
  return ['blue','mint','lilac','pink'][index];
}
function tags(items, links = false) {
  if (!items?.length) return '';
  const shown = links ? items : items.slice(0, 3);
  const tag = links ? 'button' : 'span';
  return '<span class="tags">' + shown.map(label =>
    '<' + tag + ' class="tag" style="--tag:var(--' + labelColor(label) + ')" title="' + esc(label) + '"' +
    (links ? ' data-label="' + esc(label) + '"' : '') + '>' + esc(label) + '</' + tag + '>').join('') +
    (shown.length < items.length ? '<span class="num">+' + (items.length - shown.length) + '</span>' : '') +
    '</span>';
}
function navigation() {
  const screen = source() === 'inbox' && messages.some(m => m.route === 'screen');
  const tab = name => '<button data-box="' + name + '" ' + tone(name) + ' class="' +
    (name === box ? 'active' : '') + '">' + icon(name) + names[name] +
    (library[name] ? '<span class="num">' + library[name] + '</span>' : '') + '</button>';
  $('boxes').innerHTML = ['inbox','feed','paper'].map(tab).join('') +
    '<div id="queues">' + ['later','aside'].map(tab).join('') + '</div>' +
    '<button id="more" aria-controls="extra" aria-expanded="' + !$('extra').hidden +
    '" title="Folders and Screener" class="' + (screen ? 'lit' : '') + '">' +
    icon('more') + '<span>Folders</span></button>';
  $('extra').innerHTML = ['imbox','starred','sent','all','screen','quiet','later','aside'].map(name =>
    '<button data-box="' + name + '">' + icon(name) + names[name] +
    (name === 'screen' ? '<span class="num">' + (library.screen ? 'On' : 'Off') + '</span>' :
    library[name] ? '<span class="num">' + library[name] + '</span>' : '') +
    '</button>').join('') +
    '<button data-action="autoImages" aria-pressed="' + library.images + '" title="Load sender logos through Google and external images when reading mail. External images can tell senders you opened their mail.">' +
    icon('image') + 'Auto-load images<span class="num">' + (library.images ? 'On' : 'Off') + '</span></button>' +
    (labels.length ? '<div class="section">Gmail labels</div>' + labels.map(label =>
      '<button data-label="' + esc(label) + '" title="' + esc(label) + '" style="--tag:var(--' + labelColor(label) + ')">' +
      icon('label') + '<span class="cut">' + esc(label) + '</span></button>').join('') : '') +
    '<small>' + esc(account) + '</small>';
  $('summary').innerHTML = (['inbox','feed','paper'].includes(box) ? '' :
    '<strong class="cut">' + esc(box === 'label' ? query : names[box]) + '</strong>' + (box === 'screen' ?
    '<button data-action="screen" class="' + (library.screen ? 'on' : '') + '">' +
    (library.screen ? 'Screening on' : 'Turn screening on') + '</button>' +
    '<p>Review unfamiliar senders here before they reach your Imbox, Feed or Paper Trail.</p>' :
    (box === 'later' && messages.length ? button('focus','reply','Reply to the next message','Focus &amp; Reply','focus') : '') +
    button('home','close','Back to Inbox')));
}
function renderList() {
  navigation();
  const rows = grouped();
  const section = (title, items, fresh) => !items.length ? '' :
    '<div class="section ' + (fresh ? 'fresh' : '') + '">' + title + '<span class="num">' +
    items.length + '</span></div>' + items.map(m =>
    '<button class="letter ' + (m.unread ? 'new ' : '') +
    (m.id === origin?.id ? 'selected' : '') + '" data-mid="' + m.id + '" title="' + esc(m.subject) + '">' +
    avatar(m) + '<span class="sender">' + esc(m.name) + (m.count > 1 ? ' · ' + m.count : '') +
    '</span><time>' + date(m) + '</time><span class="subject">' +
    (m.starred ? '<span class="star">★ </span>' : '') + esc(m.subject) + '</span>' + tags(m.labels) + '</button>').join('');
  const results = (box === 'inbox' || box === 'imbox') ?
    section('New for you', rows.filter(m => m.unread), true) + section('Previously seen', rows.filter(m => !m.unread)) :
    section(box === 'feed' ? 'Latest editions' : box === 'paper' ? 'Transactions' :
      box === 'screen' ? 'Waiting for review' : 'Conversations', rows);
  $('list').innerHTML = results + (!results ? '<div class="empty" style="height:200px">' +
    icon(box === 'search' ? 'search' : 'check') + (more ? 'Nothing here in recent mail.' :
    box === 'search' ? 'No matches in Gmail.' : 'You’re all caught up.') + '</div>' : '') +
    (more ? '<button class="load" data-action="load">Load older messages</button>' : '');
  watchLogos();
  return rows;
}
function showFolders(show) {
  $('extra').hidden = !show;
  $('more').setAttribute('aria-expanded', String(show));
}
function clearReader(restore = false) {
  ++reading;
  active = mail = null;
  conversation = [];
  $('reader').hidden = true;
  $('mailboxes').inert = false;
  for (const id of ['heading','tools','format','paper']) $(id).replaceChildren();
  if (restore && origin) {
    const row = $('list').querySelector('[data-mid="' + origin.id + '"]');
    if (row) {
      row.focus({preventScroll:true});
      $('list').scrollTop += row.getBoundingClientRect().top - origin.top;
    }
  } else origin = null;
}
function closeMessage() {
  if (active) remember(forwardStack);
  focusing = false;
  clearReader(true);
}
// Keep history in this window only. Never retain HTML, attachments or drafts.
const backStack = [], forwardStack = [];
function remember(stack) {
  stack.push({box, query, page, top:$('list').scrollTop, row:active, origin, images});
  if (stack.length > 50) stack.shift();
}
window.navigateMail = direction => {
  if (document.querySelector('dialog[open]')) return;
  if (!$('extra').hidden) return showFolders(false);
  const back = direction === 'back';
  if (back && active) return closeMessage();
  const target = (back ? backStack : forwardStack).pop();
  if (!target) return;
  if (target.box !== box || target.query !== query) remember(back ? forwardStack : backStack);
  go(target.box, target.query, target);
};
async function refresh(reset = false, append = false, refreshLabels = false) {
  if (!account) return;
  const ticket = ++listing;
  if (reset) {
    clearReader();
    messages = [];
    navigation();
    $('list').innerHTML = status('Getting mail…','refresh');
    $('list').scrollTop = 0;
  }
  syncing = true;
  $('refresh').classList.add('busy');
  try {
    const offset = append ? page : 0;
    const limit = append || !page ? 80 : page;
    const result = await call('list', {box:source(),query,limit,offset,refreshLabels});
    if (ticket !== listing) return;
    rememberAvatars(result);
    page = offset + limit;
    messages = append ? [...new Map([...messages,...result.rows].map(r => [r.id,r])).values()] : result.rows;
    library = result.library;
    labels = result.labels || [];
    more = result.more;
    const current = messages.find(m => m.id === active?.id);
    if (current) {active = current; if (mail) renderHeading();}
    renderList();
    return true;
  } catch (e) {
    if (ticket !== listing) return;
    if (!messages.length) $('list').innerHTML = status(e.message);
    notify(e.message);
  } finally {
    if (ticket === listing) {
      syncing = false;
      $('refresh').classList.remove('busy');
    }
  }
}
async function go(next, filter = '', restore = null) {
  const same = box === next && query === filter;
  const local = source() === 'inbox' && (routes.includes(next) || next === 'inbox');
  const reuse = (same || local) && messages.length && !syncing && (!restore || page >= restore.page);
  if (!restore) {
    if (!same) remember(backStack);
    forwardStack.length = 0;
  }
  focusing = false;
  box = next;
  $('extra').hidden = true;
  query = filter;
  $('query').value = next === 'search' ? query : '';
  if (reuse) {
    clearReader();
    $('list').scrollTop = 0;
    renderList();
  } else {
    page = restore?.page || 0;
    if (!await refresh(true)) return;
  }
  if (restore) {
    $('list').scrollTop = restore.top;
    if (restore.row) openMessage(restore.row.id, restore);
  }
}
async function openMessage(mid, restore = null) {
  const chosen = [...messages, ...conversation].find(m => m.id === mid) || restore?.row;
  if (!chosen) return;
  if (!restore) forwardStack.length = 0;
  const ticket = ++reading;
  active = chosen;
  mail = null;
  conversation = [];
  images = library.images && !focusing && restore?.images !== false;
  plain = false;
  zoom = 100;
  if ($('reader').hidden) {
    const row = $('list').querySelector('[data-mid="' + (restore?.origin?.id || mid) + '"]');
    origin = row ? {id:row.dataset.mid, top:row.getBoundingClientRect().top} : null;
    $('list').querySelector('.selected')?.classList.remove('selected');
    row?.classList.add('selected');
    $('mailboxes').inert = true;
    $('reader').hidden = false;
  }
  renderHeading();
  $('format').replaceChildren();
  $('paper').innerHTML = status('Opening message…','refresh');
  $('heading').scrollTop = $('paper').scrollTop = 0;
  $('back').focus({preventScroll:true});
  try {
    const result = await call('read',{mid});
    if (ticket !== reading) return;
    rememberAvatars(result);
    mail = result;
    conversation = result.conversation;
    plain = !mail.body.html;
    renderHeading();
    renderBody();
    if (focusing && box === 'later') draft(true);
  } catch(e) {
    if (ticket === reading) {
      focusing = false;
      $('paper').innerHTML = '<div style="height:65%">' + status(e.message) + '</div>' +
      '<button class="load" data-action="reopen">Try again</button>';
    }
  }
}
function renderHeading() {
  const m = active;
  const tool = (key, color) => button(key, key, (m[key] ? 'Remove from ' : '') + names[key],
    '<span class="word">' + names[key] + '</span>', m[key] ? 'on ' + color : '');
  const refocus = document.activeElement?.id === 'back';
  const folder = esc(box === 'label' ? query : names[box]);
  const back = 'Back to ' + folder;
  $('tools').innerHTML = '<button id="back" data-action="back" aria-label="' + back + '" title="' + back + '">' +
    icon('back') + '<span class="word cut">' + folder + '</span></button>' +
    button('reply','reply','Reply','Reply','reply') + button('replyAll','replyAll','Reply All','Reply All','reply') +
    tool('later','later') + tool('aside','aside') +
    '<span class="spacer"></span>' +
    button('starred','starred', m.starred ? 'Remove star' : 'Star in Gmail','',m.starred ? 'star' : '') +
    button('unread',m.unread ? 'read' : 'mail',m.unread ? 'Mark read' : 'Mark unread') +
    (source() === 'inbox' ? button('archive','archive','Archive this message in Gmail') : '') +
    button('close','close','Close message (Esc)','','close');
  if (refocus) $('back').focus({preventScroll:true});
  const routePicker = '<select id="route" aria-label="Route mail from this sender" title="Route mail from this sender">' +
    ['imbox','feed','paper','screen','quiet','auto'].map(k => '<option value="' + k + '" ' +
    (k === m.route ? 'selected' : '') + '>' + (names[k] || 'Automatic') + '</option>').join('') + '</select>';
  const history = conversation.length > 1 ? '<select id="thread" aria-label="Messages in conversation">' +
    conversation.map((r,i) => '<option value="' + r.id + '" ' + (m.id === r.id ? 'selected' : '') + '>' +
      (i+1) + ' of ' + conversation.length + ' · ' + esc(r.name) + ' · ' + date(r,true) + '</option>').join('') + '</select>' : '';
  const files = mail?.body.files ?? [];
  const portrait = m.address ? '<button class="portrait" data-action="photo" title="Set sender photo" aria-label="Set sender photo">' +
    avatar(m) + icon('write') + '</button>' : avatar(m);
  $('heading').innerHTML = '<h1>' + esc(m.subject) + '</h1><div class="byline">' + portrait +
    '<div class="who" title="' + esc(m.address) + ' → ' + esc(m.recipient) + '">' + esc(m.name) +
    '<div class="sub">' + esc(m.address) + '</div></div><time>' + date(m,true) + '</time>' +
    routePicker + '</div>' + tags(m.labels,true) + history + (files.length ? '<div class="files">' +
      files.map((name,i) => '<button data-file="' + i + '" title="Save ' + esc(name) + '">' +
      icon('download') + '<span class="cut">' + esc(name) + '</span></button>').join('') + '</div>' : '');
  watchLogos();
  if (!mail) $('tools').querySelectorAll('.reply').forEach(b => b.disabled = true);
}

async function changePhoto(reset) {
  const mid = active.id;
  $('senderPhoto').close();
  try {
    const result = await call('photo', {mid, reset});
    if (result.cancelled) return;
    rememberAvatars(result);
    renderList();
    if (active) renderHeading();
    notify(reset ? 'Sender photo reset.' : 'Sender photo saved on this device.');
  } catch(e) {notify(e.message);}
}
$('choosePhoto').onclick = () => changePhoto(false);
$('resetPhoto').onclick = () => changePhoto(true);
$('cancelPhoto').onclick = () => $('senderPhoto').close();

// Match related MIME parts before allowing a network request. A sender may
// use a URL as Content-Location or percent-encode the ID after "cid:".
function imageURL(source, embedded) {
  const raw = source?.trim();
  if (!raw) return '';
  let id = raw.replace(/^cid:/i,'');
  try { id = decodeURIComponent(id); } catch { /* Literal percent in an ID. */ }
  id = id.replace(/^<|>$/g,'');
  const local = embedded.get(raw) || embedded.get(id) || embedded.get(id.toLowerCase());
  if (local) return local;
  if (/^data:image\//i.test(raw)) return raw;
  if (!images || !/^(?:https?:)?\/\//i.test(raw)) return '';
  return raw.replace(/^(?:http:)?\/\//i,'https://');
}
function prepareImages(tree, body) {
  const embedded = new Map();
  for (const [name,data] of Object.entries(body.images)) {
    embedded.set(name, data);
    embedded.set(name.toLowerCase(), data);
  }
  const url = raw => imageURL(raw,embedded);
  for (const el of tree.querySelectorAll('img, picture > source')) {
    const tiny = key => /^(?:0|1)(?:px)?$/i.test(el.style[key] || el.getAttribute(key) || '');
    if (tiny('width') && tiny('height')) {
      el.remove();
      continue;
    }
    const candidates = el.getAttribute('data-srcset') || el.getAttribute('srcset') || '';
    el.removeAttribute('srcset');
    const sources = [];
    for (const candidate of candidates.split(/,\s*(?=(?:https?:|\/\/|cid:|data:image\/))/i)) {
      const match = candidate.trim().match(/^(\S+?)(\s+\d+(?:\.\d+)?[wx])?$/i);
      const src = match && url(match[1]);
      if (src) sources.push(src + (match[2] || ''));
    }
    if (sources.length) el.setAttribute('srcset',sources.join(', '));
    const src = url(el.getAttribute('data-src')) || url(el.getAttribute('data-original')) || url(el.getAttribute('src'));
    if (src) el.setAttribute('src',src);
    else el.removeAttribute('src');
    el.removeAttribute('crossorigin');
    el.removeAttribute('loading');
    el.removeAttribute('attributionsrc');
  }
  for (const el of tree.querySelectorAll('[background]')) {
    const src = url(el.getAttribute('background'));
    if (src) el.setAttribute('background',src);
    else el.removeAttribute('background');
  }
  // CSS image URLs are also subject to the frame's img-src policy.
  const css = text => text.replace(/url\(\s*(['"]?)(cid:[^'")]+|(?:http:)?\/\/[^'")]+)\1\s*\)/gi,
    (_,quote,raw) => {
      const src = url(raw);
      return src ? 'url("' + src.replace(/["\\\r\n]/g,encodeURIComponent) + '")' : 'none';
    });
  for (const el of tree.querySelectorAll('[style*="url" i]')) el.setAttribute('style',css(el.getAttribute('style')));
  for (const el of tree.querySelectorAll('style')) el.textContent = css(el.textContent);
}

// WebKit applies the shell's frame-src policy before the navigation callback.
// Use a local target that the native handler cancels. The destination stays
// in the fragment, which is never sent to a server.
function prepareLink(link) {
  const original = link.getAttribute('href')?.trim();
  link.removeAttribute('href');
  if (!original || !/^(?:(?:https?:)?\/\/|mailto:)/i.test(original)) return;
  try {
    const url = new URL(original, document.baseURI);
    if (!['http:', 'https:', 'mailto:'].includes(url.protocol)) return;
    link.href = document.baseURI + 'open#' + encodeURIComponent(url.href);
    link.title = url.href;
  } catch { /* Leave malformed URLs as ordinary text. */ }
}

function plainMessage(pre, text) {
  let cursor = 0;
  for (const match of text.matchAll(/\bhttps?:\/\/[^\s<>"']+/gi)) {
    let href = match[0].replace(/[.,!?;:]+$/, '');
    for (const [open,close] of [['(',')'],['[',']']]) {
      while (href.endsWith(close) && href.split(close).length > href.split(open).length) {
        href = href.slice(0,-1);
      }
    }
    const link = document.createElement('a');
    link.textContent = href;
    link.setAttribute('href', href);
    prepareLink(link);
    pre.append(text.slice(cursor, match.index), link);
    cursor = match.index + href.length;
  }
  pre.append(text.slice(cursor));
}

// Parse in an inert template. Only the opaque sandbox receives sender markup.
// Its CSP is stricter than the shell's and is in force before any mail styles.
function prepare(body) {
  const t = document.createElement('template');
  // A template drops <body> itself. Keep its presentation attributes on
  // an inert wrapper so e.g. newsletter background colors survive parsing.
  t.innerHTML = body.html.replace(/<body(?=[\s>])/i,'<div data-mail-body')
    .replace(/<\/body\s*>/i,'</div>');
  const tree = t.content;
  tree.querySelectorAll('script,iframe,frame,frameset,embed,object,base,meta,link,title,svg,math,template,video,audio,source:not(picture > source),form,input,button,textarea,select,noscript').forEach(el => el.remove());
  for (const el of tree.querySelectorAll('*')) {
    for (const key of el.getAttributeNames()) {
      if (/^(on.*|ping|download|target|autofocus|formaction|action|srcdoc|contenteditable|referrerpolicy)$/i.test(key)) el.removeAttribute(key);
    }
    if (el.hasAttribute('data-mail-body')) {
      if (el.hasAttribute('bgcolor')) el.style.backgroundColor = el.getAttribute('bgcolor');
      if (el.hasAttribute('text')) el.style.color = el.getAttribute('text');
    }
    if (el.hasAttribute('href')) {
      if (el.matches('a,area')) prepareLink(el);
      else el.removeAttribute('href');
    }
    // Outlook and older newsletters frequently specify fixed widths on
    // both a table and its cells. Let these blocks shrink on a small panel.
    const width = el.style.width || el.getAttribute('width') || '';
    if (/^\d+(?:px)?$/.test(width) && parseInt(width) >= 360) {
      el.style.setProperty('width','min(100%, ' + parseInt(width) + 'px)','important');
      el.removeAttribute('width');
    }
    if (el.style.minWidth.endsWith('px')) el.style.setProperty('min-width','0','important');
  }
  prepareImages(tree,body);
  const policy = "default-src 'none'; script-src 'none'; style-src 'unsafe-inline'; img-src data:" +
    (images ? " https:" : "") + "; font-src data:; base-uri 'none'; form-action 'none'; frame-src 'none'";
  const start = '<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="' +
    policy + '"><meta name="referrer" content="no-referrer"><style>html{color-scheme:light;color:#202224;zoom:' +
    zoom / 100 + '}body{box-sizing:border-box;min-height:100vh;margin:0;padding:16px;font:15px/1.5 sans-serif;overflow-wrap:anywhere}' +
    'img,table,td,div{box-sizing:border-box;max-width:100%!important} @media(max-width:660px){body{padding:6px}}' +
    'img{height:auto}pre{white-space:pre-wrap}a{cursor:pointer}</style></head><body>';
  const markup = t.innerHTML;
  tree.querySelectorAll('style').forEach(el => el.remove());
  tree.querySelectorAll('p,div,tr,br,h1,h2,h3,li').forEach(el => el.append('\n'));
  return {src:start + markup + '</body></html>', text:tree.textContent.trim()};
}
function renderBody() {
  const body = mail.body;
  const rich = body.html && (!plain || !body.plain) ? prepare(body) : null;
  const paper = $('paper');
  paper.replaceChildren();
  if (plain) {
    const pre = document.createElement('pre');
    pre.style.fontSize = (16*zoom/100) + 'px';
    plainMessage(pre, body.plain || rich?.text || 'This message has no text.');
    paper.append(pre);
  } else {
    const frame = document.createElement('iframe');
    frame.title = 'HTML email';
    frame.setAttribute('sandbox','');
    frame.referrerPolicy = 'no-referrer';
    frame.srcdoc = rich.src;
    paper.append(frame);
  }
  paper.scrollTop = 0;
  $('format').innerHTML = (body.html ? '<button data-action="plain">' + (plain ? 'Show HTML' : 'Plain text') + '</button>' : '') +
    (!plain && /(?:src(?:set)?|background|data-original)\s*=\s*["']?\s*(?:https?:)?\/\/|url\(/i.test(body.html) ?
    button('images','image',images ? 'Hide external images in this message' : 'Allow external HTTPS images for this message',
      images ? 'Hide images' : 'Load images','images') : '') +
    '<span class="spacer"></span>' + button('minus','minus','Zoom out') +
    '<button class="num" data-action="reset" title="Reset zoom">' + zoom + '%</button>' +
    button('plus','plus','Zoom in');
}

async function edit(action, value) {
  const m = active;
  const result = await call('edit',{action,mid:m?.id,value});
  library = result.library;
  if (action === 'images') {
    renderList();
    if (active) renderHeading();
    notify(value ? 'Sender logos and external images enabled.' : 'Sender logos and automatic external images disabled.');
    return;
  }
  if (action === 'screen') {
    navigation();
    notify(value ? 'New senders will go to The Screener.' : 'New senders will be sorted automatically.');
    return;
  }
  const apply = row => {
    if (action === 'route' && row.address === m.address) row.route = value === 'auto' ? row.bucket : value;
    if (action !== 'route' && row.thread === m.thread) row[action] = value;
  };
  [...messages,...conversation,m].forEach(apply);
  if (box === action && !value) messages = messages.filter(row => row.thread !== m.thread);
  const rows = renderList();
  if (m === active && !rows.some(row => row.thread === m.thread)) {
    clearReader();
    renderList();
  } else if (active) renderHeading();
  if (action === 'route') notify(value === 'auto' ? 'Automatic sorting restored.' : 'Mail from this sender goes to ' + names[value] + '.');
}
async function flag(action) {
  const m = active, value = !m[action];
  await call('flag', {action,value,mid:m.id});
  m[action] = value;
  [...messages,...conversation].filter(r => r.id === m.id).forEach(r => r[action] = value);
  if (action === 'archive') {
    messages = messages.filter(r => r.id !== m.id);
    if (m === active) clearReader();
    notify('Archived in Gmail.');
  } else if (active) renderHeading();
  renderList();
  refresh();
}
function draft(reply, all = false) {
  if (!account || (reply && !mail)) return;
  const m = reply ? active : null;
  replyId = m?.id;
  $('draftTitle').textContent = all ? 'Reply All' : reply ? 'Reply' : 'Write';
  $('to').value = all ? mail.replyAllTo : m ? mail.replyTo : '';
  $('cc').value = all ? mail.replyAllCc : '';
  $('subject').value = m ? (/^re:/i.test(m.subject) ? '' : 'Re: ') + m.subject : '';
  $('body').value = '';
  $('from').textContent = 'From ' + account;
  $('sendError').textContent = '';
  $('compose').showModal();
  $(reply ? 'body' : 'to').focus();
}
function cancelDraft() {
  if (!$('send').disabled && (!$('body').value || confirm('Discard this draft?'))) {
    focusing = false;
    $('compose').close();
  }
}
$('compose').oncancel = e => {e.preventDefault();cancelDraft();};
$('cancel').onclick = cancelDraft;
$('draft').onkeydown = e => {
  if (e.key === 'Enter' && e.target.tagName === 'INPUT') {
    e.preventDefault();
    $(e.target.id === 'subject' ? 'body' : 'subject').focus();
  }
};
$('draft').onsubmit = async e => {
  e.preventDefault();
  if ($('send').disabled) return;
  $('send').disabled = true;
  $('sendError').textContent = 'Sending…';
  try {
    await call('send',{to:$('to').value,cc:$('cc').value,subject:$('subject').value,body:$('body').value,mid:replyId});
    $('compose').close();
    $('draft').reset();
    notify('Message sent.');
    if (focusing) {
      try {
        await edit('later',false);
        if (!messages.length) {focusing = false;notify('All replies sent.');}
        else openMessage(messages[0].id);
      } catch(err) {
        focusing = false;
        notify('Message sent. Couldn’t update Reply Later.');
      }
    } else refresh();
  } catch(e) { $('sendError').textContent = e.message; }
  finally { $('send').disabled = false; }
};
document.addEventListener('click', async event => {
  const b = event.target.closest('button');
  if (b?.id === 'more') { showFolders($('extra').hidden); return; }
  if (!event.target.closest('#extra')) showFolders(false);
  if (!b || b.closest('dialog')) return;
  const {mid,box:next,action,file} = b.dataset;
  if (b.dataset.label) return go('label', b.dataset.label);
  if (next) return go(next);
  if (mid) return openMessage(mid);
  try {
    if (file !== undefined) {
      const res = await call('save',{mid:active.id,index:Number(file),name:mail.body.files[file]});
      if (!res.cancelled) notify('Attachment saved.');
      return;
    }
    switch (action || b.id) {
      case 'photo':
        $('photoAddress').textContent = active.address;
        $('resetPhoto').hidden = !customPhoto(active);
        $('senderPhoto').showModal();
        break;
      case 'home': go('inbox'); break;
      case 'refresh': refresh(false,false,true); break;
      case 'back': case 'close': closeMessage(); break;
      case 'reopen': openMessage(active.id); break;
      case 'write': draft(false); break;
      case 'reply': draft(true); break;
      case 'replyAll': draft(true,true); break;
      case 'focus':
        focusing = true;
        if (mail) draft(true);
        else openMessage(messages[0].id);
        break;
      case 'load': if (!syncing) {b.textContent = 'Loading…'; refresh(false,true);} break;
      case 'screen': await edit('screen',!library.screen); break;
      case 'autoImages': await edit('images',!library.images); break;
      case 'later': case 'aside': await edit(action,!active[action]); break;
      case 'unread': case 'starred': case 'archive': await flag(action); break;
      case 'plain': plain = !plain; renderBody(); break;
      case 'images': images = !images; renderBody(); break;
      case 'plus': case 'minus': case 'reset':
        zoom = action === 'reset' ? 100 : Math.max(60,Math.min(200,zoom + (action === 'plus' ? 10 : -10)));
        renderBody();
    }
  } catch(e) {notify(e.message);}
});
$('heading').onchange = async e => {
  if (e.target.id === 'thread') openMessage(e.target.value);
  if (e.target.id === 'route') {
    try {await edit('route',e.target.value);}
    catch(err) {notify(err.message);if (active) renderHeading();}
  }
};
$('search').onsubmit = e => {
  e.preventDefault();
  const term = $('query').value.trim();
  go(term ? 'search' : 'inbox', term);
};
$('query').oninput = () => {if (box === 'search' && !$('query').value) go('inbox');};
document.addEventListener('keydown', e => {
  if (document.querySelector('dialog[open]')) return;
  if (e.ctrlKey && e.key === 'k') {e.preventDefault();$('query').focus();$('query').select();}
  if (e.key === 'Escape') {
    if (!$('extra').hidden) showFolders(false);
    else if (active) closeMessage();
    else if (box !== 'inbox') go('inbox');
  }
});
async function connect(credentials) {
  $('list').innerHTML = status('Connecting to Gmail…','refresh');
  $('loginHelp').textContent = 'Connecting…';
  $('account').querySelectorAll('button').forEach(b => b.disabled = true);
  try {
    const result = await call('connect', credentials);
    portraits.clear();
    logos.clear();
    account = result.address;
    $('login').close();
    refresh(true);
  } catch(e) {
    $('loginHelp').textContent = e.message;
    if (!$('login').open) $('login').showModal();
  } finally {
    $('account').querySelectorAll('button').forEach(b => b.disabled = false);
  }
}
$('account').onsubmit = e => {
  e.preventDefault();
  connect({address:$('address').value,password:$('password').value});
  $('password').value = '';
};
$('login').oncancel = e => e.preventDefault();
$('retry').onclick = () => connect();
setInterval(() => {
  if (account && !syncing && !$('compose').open) refresh();
},90000);
// A focused, sandboxed email frame cannot bubble its Escape key to the shell.
window.escapeFromEmail = () => {
  if (document.activeElement?.tagName === 'IFRAME' && !$('compose').open) closeMessage();
};
navigation();
connect();
})();
