(() => {
  if (location.origin !== 'https://diskgeek.com' || navigator.doNotTrack === '1' ||
      navigator.globalPrivacyControl || navigator.webdriver) return;
  const pages = ['home','windows-disk-analyzer','ai-agent-cli','ntfs-hard-links',
    'windirstat-vs-disk-geek-x',
    'ai-agent-disk-growth','c-drive-full',
    'find-large-files-powershell','portable-disk-analyzer',
    'pricing','commercial','checkout','contact','privacy','refund','terms'];
  const page = location.pathname.slice(1).replace(/\.html$/, '') || 'home';
  if (!pages.includes(page)) return;

  function count(action) {
    fetch('/m-' + page + '-' + action + '.txt', {
      cache: 'no-store', credentials: 'omit', referrerPolicy: 'no-referrer',
      keepalive: true, mode: 'same-origin'
    }).catch(() => {});
  }
  function view() {
    if (document.visibilityState !== 'visible') return;
    document.removeEventListener('visibilitychange', view);
    count('view');
    if (!document.referrer) return;
    const host = new URL(document.referrer).hostname;
    if (host === location.hostname) return;
    if (/^(www\.)?(google\.com|bing\.com|duckduckgo\.com)$/.test(host)) count('search');
    else if (/^(www\.)?(chatgpt\.com|perplexity\.ai|claude\.ai|gemini\.google\.com|copilot\.microsoft\.com)$/.test(host)) count('ai');
    else count('other');
  }
  document.addEventListener('visibilitychange', view);
  view();
  document.addEventListener('dgx-copy', () => count('copy'));
  document.addEventListener('dgx-checkout', () => count('handoff'));
  function click(event) {
    if (!event.isTrusted || event.button > 1) return;
    const link = event.target.closest('a[href]');
    if (!link) return;
    if (link.hostname === 'github.com') {
      count(/\/(DiskGeekX\.exe|DiskGeekX-v[\d.]+-win64\.zip)$/.test(link.pathname) ? 'download' : 'github');
    } else if (link.protocol === 'mailto:') {
      if (link.closest('.dgx-modal')) return;
      const subject = new URL(link.href).searchParams.get('subject') || '';
      if (/evaluation|trial/i.test(subject)) count('trial');
      else if (/quote|license|commercial/i.test(subject)) count('quote');
    } else if (link.origin === location.origin) {
      if (link.pathname === '/checkout') count('buy');
      if (['/commercial','/pricing'].includes(link.pathname)) count('license');
    }
  }
  document.addEventListener('click', click, true);
  document.addEventListener('auxclick', click, true);
})();
