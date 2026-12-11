export function initProfessorTour() {
  const root = document.querySelector<HTMLElement>('[data-professor-tour]');
  if (!root) return;
  const stages = [...root.querySelectorAll<HTMLElement>('[data-stage]')];
  const links = [...root.querySelectorAll<HTMLAnchorElement>('[data-step-link]')];
  const walkthrough = root.querySelector<HTMLElement>('#walkthrough')!;
  const previous = root.querySelector<HTMLAnchorElement>('[data-previous]')!;
  const next = root.querySelector<HTMLAnchorElement>('[data-next]')!;
  const progress = root.querySelector<HTMLElement>('[data-progress]')!;
  let current = 0;

  function select(index: number, focus = false) {
    current = index;
    stages.forEach((stage, i) => { stage.hidden = i !== index; });
    links.forEach((link, i) => {
      if (i === index) link.setAttribute('aria-current', 'step');
      else link.removeAttribute('aria-current');
    });
    previous.hidden = index === 0;
    previous.href = `#${stages[Math.max(0, index - 1)].id}`;
    next.hidden = index === stages.length - 1;
    next.href = `#${stages[Math.min(stages.length - 1, index + 1)].id}`;
    progress.textContent = `${index + 1} / ${stages.length}`;
    if (focus) stages[index].querySelector<HTMLElement>('h2')?.focus({ preventScroll: true });
  }

  function fromHash() {
    const index = indexForHash(location.hash);
    if (index >= 0) select(index);
    else if (!location.hash) select(0);
  }

  function indexForHash(hash: string) {
    return stages.findIndex((stage) => `#${stage.id}` === hash);
  }

  root.addEventListener('click', (event) => {
    const link = (event.target as Element).closest<HTMLAnchorElement>('a[href^="#"]');
    if (!link || event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
    const index = indexForHash(link.getAttribute('href') ?? '');
    if (index < 0) return;
    event.preventDefault();
    history.pushState(null, '', `#${stages[index].id}`);
    select(index, true);
    walkthrough.scrollIntoView({ block: 'start' });
  });
  window.addEventListener('hashchange', fromHash);
  window.addEventListener('popstate', fromHash);
  select(0);
  fromHash();
  progress.hidden = false;
  root.querySelector<HTMLElement>('.transport')!.hidden = false;

  const initialHash = location.hash;
  const navigation = performance.getEntriesByType('navigation')[0] as PerformanceNavigationTiming | undefined;
  if (navigation?.type === 'navigate' && indexForHash(initialHash) >= 0) {
    // The browser first scrolls to the stage, below the step selector on phones.
    window.addEventListener('load', () => {
      requestAnimationFrame(() => {
        if (location.hash === initialHash) walkthrough.scrollIntoView({ block: 'start', behavior: 'instant' });
      });
    }, { once: true });
  }

  const copy = root.querySelector<HTMLButtonElement>('[data-copy]')!;
  const status = root.querySelector<HTMLElement>('[data-copy-status]')!;
  copy.hidden = false;
  copy.addEventListener('click', async () => {
    const source = root.querySelector<HTMLElement>('[data-starter]')!;
    try {
      await navigator.clipboard.writeText(source.textContent ?? '');
      status.textContent = status.dataset.copied ?? '';
    } catch {
      const range = document.createRange();
      range.selectNodeContents(source);
      window.getSelection()?.removeAllRanges();
      window.getSelection()?.addRange(range);
      status.textContent = status.dataset.failed ?? '';
    }
  });

  const print = root.querySelector<HTMLButtonElement>('[data-print]')!;
  print.hidden = false;
  print.addEventListener('click', () => window.print());
  let closedNotes: HTMLDetailsElement[] = [];
  window.addEventListener('beforeprint', () => {
    closedNotes = [...root.querySelectorAll<HTMLDetailsElement>('details:not([open])')];
    closedNotes.forEach((note) => { note.open = true; });
  });
  window.addEventListener('afterprint', () => {
    closedNotes.forEach((note) => { note.open = false; });
    closedNotes = [];
    select(current);
  });
}
