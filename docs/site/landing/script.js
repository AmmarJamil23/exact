(() => {
  const { metrics } = JSON.parse(document.getElementById('benchmark-data').textContent);
  const icons = {
    exact:
      '<svg width="17" height="17" viewBox="0 0 17 17" fill="none" xmlns="http://www.w3.org/2000/svg"><rect x="0.5" y="0.5" width="16" height="16" stroke="currentColor"/><rect x="0.5" y="0.5" width="8" height="16" stroke="currentColor"/><rect x="8.5" y="0.5" width="8" height="8" stroke="currentColor"/><rect x="8.5" y="0.5" width="4" height="8" stroke="currentColor"/><rect x="12.5" y="0.5" width="4" height="4" stroke="currentColor"/></svg>',
  };
  const table = document.querySelector('table');
  const cols = document.createElement('colgroup');
  cols.innerHTML = '<col style="width:34px"><col style="width:126px"><col><col style="width:82px">';
  table.prepend(cols);
  const categories = document.querySelector('.category-items');
  const metricTabs = document.querySelector('.metrics');
  const groups = [...new Set(metrics.map((metric) => metric.group))];
  let currentMetric = metrics[0];
  const remembered = new Map(groups.map((group) => [group, metrics.find((metric) => metric.group === group).id]));
  categories.setAttribute('role', 'tablist');
  categories.setAttribute('aria-label', 'Benchmark categories');
  metricTabs.setAttribute('role', 'tablist');
  metricTabs.setAttribute('aria-label', 'Benchmark metrics');
  const panel = document.createElement('div');
  panel.id = 'benchmark-panel';
  panel.setAttribute('role', 'tabpanel');
  panel.tabIndex = 0;
  table.before(panel);
  panel.append(table);
  const status = document.createElement('p');
  status.className = 'sr-only';
  status.setAttribute('role', 'status');
  panel.append(status);

  // Observe the track rather than the scaled bar so zero-width values stay valid.
  const reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)');
  // One shared timeline for visible content below the hero, ordered by vertical position.
  let heroReadyAt = 0,
    revealCursor = 0,
    revealFrame = 0;
  const revealQueue = [],
    revealTimers = new Map();
  function queueStackReveal(element, reveal) {
    if (reducedMotion.matches) {
      reveal();
      return;
    }
    revealQueue.push({ element, reveal });
    if (revealFrame) return;
    revealFrame = requestAnimationFrame(() => {
      revealFrame = 0;
      const items = revealQueue
        .splice(0)
        .filter((item) => item.element.isConnected)
        .sort((a, b) => a.element.getBoundingClientRect().top - b.element.getBoundingClientRect().top);
      let previousTop = -Infinity;
      let due = Math.max(performance.now(), heroReadyAt, revealCursor);
      for (const item of items) {
        const top = item.element.getBoundingClientRect().top;
        if (top - previousTop > 8 && previousTop !== -Infinity) due += 130;
        previousTop = top;
        const timer = setTimeout(
          () => {
            revealTimers.delete(timer);
            if (item.element.isConnected) item.reveal();
          },
          Math.max(0, due - performance.now()),
        );
        revealTimers.set(timer, item.reveal);
      }
      revealCursor = due + 130;
    });
  }
  reducedMotion.addEventListener('change', () => {
    if (!reducedMotion.matches) return;
    revealTimers.forEach((reveal, timer) => {
      clearTimeout(timer);
      reveal();
    });
    revealTimers.clear();
    revealQueue.splice(0).forEach((item) => item.reveal());
    document.querySelectorAll('.stack-wait').forEach((el) => el.classList.add('stack-shown'));
  });

  const barObserver =
    'IntersectionObserver' in window
      ? new IntersectionObserver(
          (entries) => {
            entries.forEach((entry) => {
              if (!entry.isIntersecting) return;
              queueStackReveal(entry.target, () => entry.target.querySelector('.bar')?.classList.add('is-revealed'));
              barObserver.unobserve(entry.target);
            });
          },
          { threshold: 0.5 },
        )
      : null;
  function revealBars() {
    barObserver?.disconnect();
    document.querySelectorAll('#results .track').forEach((track, index) => {
      const bar = track.querySelector('.bar');
      if (reducedMotion.matches || !barObserver) return;
      bar.classList.add('reveal-ready');
      bar.style.setProperty('--reveal-delay', Math.min(index, 5) * 45 + 'ms');
      barObserver.observe(track);
    });
  }
  reducedMotion.addEventListener('change', () => {
    if (reducedMotion.matches) {
      barObserver?.disconnect();
      document.querySelectorAll('.reveal-ready').forEach((bar) => bar.classList.add('is-revealed'));
      document.querySelector('.logo-reveal').classList.remove('is-animating');
    }
  });

  function render() {
    if (!categories.querySelector('button'))
      categories.innerHTML = groups
        .map(
          (group, index) =>
            '<button type="button" role="tab" id="category-' +
            index +
            '" aria-selected="' +
            (group === currentMetric.group) +
            '" tabindex="' +
            (group === currentMetric.group ? 0 : -1) +
            '" class="' +
            (group === currentMetric.group ? 'active' : '') +
            '" data-group="' +
            group +
            '">' +
            group +
            '</button>',
        )
        .join('');
    categories.querySelectorAll('button').forEach((button) => {
      const selected = button.dataset.group === currentMetric.group;
      button.classList.toggle('active', selected);
      button.setAttribute('aria-selected', String(selected));
      button.tabIndex = selected ? 0 : -1;
    });
    metricTabs.innerHTML = metrics
      .filter((metric) => metric.group === currentMetric.group)
      .map(
        (metric) =>
          '<button type="button" role="tab" id="metric-' +
          metric.id +
          '" aria-controls="benchmark-panel" aria-selected="' +
          (metric.id === currentMetric.id) +
          '" tabindex="' +
          (metric.id === currentMetric.id ? 0 : -1) +
          '" class="' +
          (metric.id === currentMetric.id ? 'selected' : '') +
          '" data-metric="' +
          metric.id +
          '" title="' +
          (metric.description || metric.label) +
          '">' +
          metric.label +
          (['lcp-desktop', 'lcp-mobile'].includes(metric.id)
            ? '<svg class="lucide info-icon" aria-hidden="true" focusable="false" xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" > <circle cx="12" cy="12" r="10" /> <path d="M12 16v-4" /> <path d="M12 8h.01" /> </svg>'
            : '') +
          '</button>',
      )
      .join('');
    panel.setAttribute('aria-labelledby', 'metric-' + currentMetric.id);
    table.querySelector('caption').textContent =
      currentMetric.label +
      (currentMetric.group === 'Weight' ? ' — recorded bytes' : ' — median') +
      (currentMetric.unit ? ' (' + currentMetric.unit + ')' : '');
    document.querySelector('#results').innerHTML = currentMetric.rows
      .map(
        (row) =>
          '<tr data-route="' +
          row.id +
          '"><td>' +
          row.rank +
          '</td><td><span class="framework"><span class="icon ' +
          row.icon +
          '" aria-hidden="true">' +
          icons[row.icon] +
          '</span>' +
          row.name +
          '</span></td><td class="bar-cell">' +
          (row.value === null
            ? ''
            : '<div class="track" aria-hidden="true"><div class="bar ' +
              'best' +
              '" style="width:' +
              row.width +
              '%"></div></div>') +
          '</td><td class="median"' +
          (row.value === null ? ' aria-label="Not available" title="No result provided"' : '') +
          '>' +
          row.display +
          '</td></tr>',
      )
      .join('');
    revealBars();
    requestAnimationFrame(() => refreshPageText());
    status.textContent = currentMetric.label + ' selected.';
    document.getElementById('metric-description').textContent = currentMetric.description;
  }
  function selectMetric(id) {
    categories.dataset.textRevealed = 'true';
    metricTabs.dataset.textRevealed = 'true';
    currentMetric = metrics.find((metric) => metric.id === id);
    remembered.set(currentMetric.group, id);
    render();
  }
  [categories, metricTabs].forEach((tablist) => {
    tablist.addEventListener('click', (event) => {
      const button = event.target.closest('button');
      if (!button) return;
      const id = button.id;
      selectMetric(button.dataset.metric || remembered.get(button.dataset.group));
      document.getElementById(id).focus({ preventScroll: true });
    });
    tablist.addEventListener('keydown', (event) => {
      if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
      const buttons = [...tablist.querySelectorAll('button')];
      const index = buttons.indexOf(event.target);
      if (index < 0) return;
      event.preventDefault();
      const next =
        event.key === 'Home'
          ? 0
          : event.key === 'End'
            ? buttons.length - 1
            : (index + (event.key === 'ArrowRight' ? 1 : -1) + buttons.length) % buttons.length;
      buttons[next].click();
    });
  });
  render();

  const logo = document.querySelector('.logo-reveal');
  if (!reducedMotion.matches) {
    if ('IntersectionObserver' in window) {
      const logoObserver = new IntersectionObserver(
        (entries) => {
          if (entries.some((entry) => entry.isIntersecting)) {
            if (!reducedMotion.matches) logo.classList.add('is-animating');
            logoObserver.disconnect();
          }
        },
        { threshold: 1 },
      );
      logoObserver.observe(document.querySelector('.brand'));
    } else {
      logo.classList.add('is-animating');
    }
  }

  const footerSpiral = document.querySelector('footer .spiral');
  if (footerSpiral && 'IntersectionObserver' in window && !reducedMotion.matches) {
    footerSpiral.classList.add('trace-ready');
    const spiralObserver = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          queueStackReveal(footerSpiral, () => footerSpiral.classList.add('is-in-view'));
          spiralObserver.disconnect();
        }
      },
      { threshold: 0.2 },
    );
    spiralObserver.observe(footerSpiral);
    reducedMotion.addEventListener('change', () => {
      if (reducedMotion.matches) {
        spiralObserver.disconnect();
        footerSpiral.classList.remove('trace-ready');
      }
    });
  }

  // Measure actual wrapped lines so the swipe follows the responsive typography.
  const introParagraph = document.querySelector('.intro>p');
  const introSection = document.querySelector('.intro');
  const originalIntroHTML = introParagraph.innerHTML;
  const originalIntroText = introParagraph.textContent;
  let introWidth = 0;
  function buildIntroLines(animate) {
    introParagraph.innerHTML = originalIntroHTML;
    const words = [];
    const walker = document.createTreeWalker(introParagraph, NodeFilter.SHOW_TEXT);
    let node;
    while ((node = walker.nextNode())) {
      for (const word of node.textContent.match(/\S+/g) || []) {
        words.push({ text: word, bold: !!node.parentElement.closest('strong') });
      }
    }
    const accessible = document.createElement('span');
    accessible.className = 'sr-only intro-accessible';
    accessible.textContent = originalIntroText;
    const visual = document.createElement('span');
    visual.className = 'intro-lines';
    visual.setAttribute('aria-hidden', 'true');
    words.forEach((word, index) => {
      const span = document.createElement(word.bold ? 'strong' : 'span');
      span.textContent = word.text;
      visual.append(span);
      if (index < words.length - 1) visual.append(' ');
    });
    introParagraph.replaceChildren(accessible, visual);
    const groups = [];
    let lastTop = -Infinity;
    [...visual.children].forEach((word) => {
      const top = word.getBoundingClientRect().top;
      if (Math.abs(top - lastTop) > 2) {
        groups.push([]);
        lastTop = top;
      }
      groups.at(-1).push(word);
    });
    const fragment = document.createDocumentFragment();
    groups.forEach((group, index) => {
      const line = document.createElement('span');
      line.className = 'intro-line';
      line.style.setProperty('--line-index', index);
      group.forEach((word, i) => {
        line.append(word);
        if (i < group.length - 1) line.append(' ');
      });
      fragment.append(line);
    });
    visual.replaceChildren(fragment);
    visual.classList.toggle('swipe-reveal', animate && !reducedMotion.matches);
    if (animate) {
      introSection.style.setProperty('--intro-copy-end', 120 + Math.max(0, groups.length - 1) * 150 + 1200 + 'ms');
    }
    introWidth = introParagraph.getBoundingClientRect().width;
  }
  buildIntroLines(true);
  heroReadyAt =
    performance.now() +
    (reducedMotion.matches ? 0 : parseFloat(introSection.style.getPropertyValue('--intro-copy-end')) + 1450);
  if ('IntersectionObserver' in window && !reducedMotion.matches) {
    const sectionObserver = new IntersectionObserver(
      (entries) => {
        entries.forEach((entry) => {
          if (entry.isIntersecting) {
            queueStackReveal(entry.target, () => entry.target.classList.add('stack-shown'));
            sectionObserver.unobserve(entry.target);
          }
        });
      },
      { threshold: 0 },
    );
    document.querySelectorAll('.benchmarks,.principles,footer').forEach((section) => {
      section.classList.add('stack-wait');
      sectionObserver.observe(section);
    });
  }
  if ('ResizeObserver' in window) {
    new ResizeObserver(() => {
      if (Math.abs(introParagraph.getBoundingClientRect().width - introWidth) > 1) buildIntroLines(false);
    }).observe(introParagraph);
  }
  reducedMotion.addEventListener('change', () => {
    if (reducedMotion.matches) introParagraph.querySelector('.intro-lines')?.classList.remove('swipe-reveal');
  });

  // Wrap only text, preserving links, buttons, icons, and accessible names.
  const textRevealObserver =
    'IntersectionObserver' in window
      ? new IntersectionObserver(
          (entries) => {
            entries.forEach((entry) => {
              if (entry.isIntersecting) {
                const show = () => entry.target.classList.add('text-shown');
                if (entry.target.closest('.benchmarks,.principles,footer')) queueStackReveal(entry.target, show);
                else show();
                textRevealObserver.unobserve(entry.target);
              }
            });
          },
          { threshold: 0.15 },
        )
      : null;
  function refreshPageText(animate = true) {
    const pending = [];
    for (const root of [document.querySelector('main')]) {
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      let node;
      while ((node = walker.nextNode())) {
        if (
          !node.textContent.trim() ||
          node.parentElement.closest('.text-swipe,.intro>p,.sr-only,svg,script,[aria-hidden="true"]')
        )
          continue;
        node.textContent = node.textContent.replace(/\s+/g, ' ');
        const range = document.createRange();
        const parts = [];
        let top = null;
        for (const match of node.textContent.matchAll(/\S+\s*/g)) {
          range.setStart(node, match.index);
          range.setEnd(node, match.index + match[0].trimEnd().length);
          const rect = range.getBoundingClientRect();
          if (!rect.width || !rect.height) continue;
          if (top === null || Math.abs(rect.top - top) > 2) {
            parts.push({ start: match.index, end: match.index + match[0].length });
            top = rect.top;
          } else parts.at(-1).end = match.index + match[0].length;
        }
        if (parts.length) pending.push({ node, parts });
      }
    }
    for (const { node, parts } of pending) {
      const fragment = document.createDocumentFragment();
      let cursor = 0;
      const shouldAnimate = animate && !node.parentElement.closest('[data-text-revealed="true"]');
      parts.forEach((part, index) => {
        if (part.start > cursor) fragment.append(node.textContent.slice(cursor, part.start));
        const span = document.createElement('span');
        span.className = 'text-swipe';
        span.textContent = node.textContent.slice(part.start, part.end);
        span.style.setProperty('--text-line-delay', Math.min(index, 8) * 150 + 'ms');
        if (shouldAnimate && !reducedMotion.matches && textRevealObserver) {
          span.classList.add('text-ready');
          textRevealObserver.observe(span);
        }
        fragment.append(span);
        cursor = part.end;
      });
      if (cursor < node.textContent.length) fragment.append(node.textContent.slice(cursor));
      node.replaceWith(fragment);
    }
  }
  refreshPageText();
  document.addEventListener('focusin', (event) => {
    event.target.querySelectorAll?.('.text-ready').forEach((span) => {
      span.classList.add('text-shown');
      textRevealObserver?.unobserve(span);
    });
  });
  let textLayoutWidth = window.innerWidth;
  window.addEventListener(
    'resize',
    () => {
      if (window.innerWidth === textLayoutWidth) return;
      textLayoutWidth = window.innerWidth;
      textRevealObserver?.disconnect();
      document
        .querySelectorAll('.text-swipe')
        .forEach((span) => span.replaceWith(document.createTextNode(span.textContent)));
      document.querySelector('main').normalize();
      refreshPageText(false);
    },
    { passive: true },
  );
  reducedMotion.addEventListener('change', () => {
    if (reducedMotion.matches) {
      textRevealObserver?.disconnect();
      document.querySelectorAll('.text-ready').forEach((span) => span.classList.remove('text-ready'));
    }
  });

  document.documentElement.dataset.landingReady = 'true';
})();
