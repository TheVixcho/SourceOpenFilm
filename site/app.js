// SourceOpenFilm site: language switch (en / es / pt), the OS-aware download button and the
// motion (plain scroll reveal, progress bar) and the information accordion.
// No framework and no backend: the page is static and works without this script
// (the English text is already in the HTML and nothing stays hidden).
(() => {
  const LANGS = ['en', 'es', 'pt'];
  const RELEASES = 'https://github.com/TheVixcho/SourceOpenFilm/releases/latest';
  const FILES = {
    linux: ['Linux', RELEASES + '/download/SourceOpenFilm-linux-x64.tar.gz'],
    windows: ['Windows', RELEASES + '/download/SourceOpenFilm-windows-x64-setup.exe'],
  };
  const reduceMotion = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const cache = {};
  let strings = {};

  /* ---------- language ---------- */

  /** Desktop OS of the visitor, or null (phones, macOS and anything unknown). */
  function detectOs() {
    const ua = navigator.userAgent || '';
    if (/Android|iPhone|iPad|iPod|Mobile/i.test(ua)) return null;
    const platform = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || '';
    if (/Win/i.test(platform) || /Windows/i.test(ua)) return 'windows';
    if (/Mac/i.test(platform) || /Macintosh/i.test(ua)) return null;
    if (/Linux|X11|CrOS/i.test(platform + ' ' + ua)) return 'linux';
    return null;
  }
  const os = detectOs();

  function pickLang() {
    const url = new URLSearchParams(location.search).get('lang');
    const saved = (() => { try { return localStorage.getItem('sof-lang'); } catch { return null; } })();
    const guess = (navigator.languages || [navigator.language || 'en']).map(l => l.slice(0, 2).toLowerCase()).find(l => LANGS.includes(l));
    return [url, saved, guess].find(l => LANGS.includes(l)) || 'en';
  }

  async function load(lang) {
    if (!cache[lang]) {
      const res = await fetch(`i18n/${lang}.json`);
      if (!res.ok) throw new Error(`i18n ${lang}: ${res.status}`);
      cache[lang] = await res.json();
    }
    return cache[lang];
  }

  const t = key => strings[key];

  function apply(lang) {
    document.documentElement.lang = lang;
    document.querySelectorAll('[data-i18n]').forEach(el => { if (t(el.dataset.i18n) != null) el.textContent = t(el.dataset.i18n); });
    document.querySelectorAll('[data-i18n-alt]').forEach(el => { if (t(el.dataset.i18nAlt) != null) el.alt = t(el.dataset.i18nAlt); });
    document.querySelectorAll('[data-i18n-aria]').forEach(el => { if (t(el.dataset.i18nAria) != null) el.setAttribute('aria-label', t(el.dataset.i18nAria)); });
    document.querySelectorAll('[data-i18n-content]').forEach(el => { if (t(el.dataset.i18nContent) != null) el.setAttribute('content', t(el.dataset.i18nContent)); });
    document.title = t('meta_title') || document.title;
    document.querySelectorAll('[data-lang]').forEach(b => b.setAttribute('aria-pressed', String(b.dataset.lang === lang)));
    updateDownload();
  }

  /** The hero button names the visitor's OS and downloads its installer straight away. */
  function updateDownload() {
    const link = document.getElementById('dl-primary');
    const label = document.getElementById('dl-primary-label');
    if (os && link && label) {
      link.href = FILES[os][1];
      label.textContent = (t('btn_download_os') || 'Download for {os}').replace('{os}', FILES[os][0]);
    }
    document.querySelectorAll('[data-os]').forEach(card => {
      const mine = card.dataset.os === os;
      card.classList.toggle('is-mine', mine);
      if (mine) card.parentElement.prepend(card);
    });
  }

  async function setLang(lang, remember) {
    try {
      strings = await load(lang);
    } catch (err) {
      console.warn(err); // e.g. opened from file://: keep the English text already in the page
      return;
    }
    if (remember) { try { localStorage.setItem('sof-lang', lang); } catch { /* private mode */ } }
    apply(lang);
  }

  document.querySelectorAll('[data-lang]').forEach(b => b.addEventListener('click', () => setLang(b.dataset.lang, true)));
  setLang(pickLang(), false);

  /* ---------- motion ---------- */

  // Children of [data-stagger] reveal one after another.
  document.querySelectorAll('[data-stagger]').forEach(box => {
    [...box.children].forEach((el, i) => {
      el.classList.add('reveal');
      el.style.setProperty('--d', Math.min(i, 8));
    });
  });

  const reveals = document.querySelectorAll('.reveal, .reveal-media, .spec-row');
  if ('IntersectionObserver' in window && !reduceMotion) {
    const io = new IntersectionObserver(entries => {
      entries.forEach(e => {
        if (!e.isIntersecting) return;
        const el = e.target;
        el.classList.add('is-in');
        io.unobserve(el);
        // Once shown, drop the reveal transition so hover effects react without its delay.
        setTimeout(() => el.classList.remove('reveal'), 2200);
      });
    }, { threshold: 0.12, rootMargin: '0px 0px -6% 0px' });
    reveals.forEach(el => io.observe(el));
  } else {
    reveals.forEach(el => el.classList.add('is-in'));
  }

  // Accordion: links such as #download open that item; only one stays open (also where
  // <details name="..."> is not supported yet).
  const items = [...document.querySelectorAll('.acc-item')];
  items.forEach(d => d.addEventListener('toggle', () => { if (d.open) items.forEach(o => { if (o !== d) o.open = false; }); }));
  function openFromHash() {
    const el = location.hash && document.getElementById(location.hash.slice(1));
    if (el && el.classList.contains('acc-item')) { el.open = true; el.scrollIntoView(); }
  }
  addEventListener('hashchange', openFromHash);
  openFromHash();

  // One rAF-throttled scroll handler: progress bar and header state only.
  const bar = document.getElementById('progress');
  const header = document.getElementById('header');
  let ticking = false;
  function onScroll() {
    ticking = false;
    const y = scrollY;
    const max = document.documentElement.scrollHeight - innerHeight;
    if (bar) bar.style.transform = `scaleX(${max > 0 ? Math.min(y / max, 1) : 0})`;
    if (header) header.classList.toggle('is-stuck', y > 12);
  }
  addEventListener('scroll', () => { if (!ticking) { ticking = true; requestAnimationFrame(onScroll); } }, { passive: true });
  onScroll();
})();
