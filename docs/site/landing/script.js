(() => {
  const controls = document.querySelector('.metrics');
  controls.addEventListener('change', ({ target }) => {
    document.getElementById('statistic').textContent = target.labels[0].textContent.trim() + ' LCP';
    for (const row of document.querySelectorAll('#results tr')) {
      const time = row.dataset[target.value];
      row.querySelector('.bar').style.setProperty('--time', time);
      row.lastElementChild.textContent = time + ' ms';
    }
  });
  controls.hidden = false;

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
  if (!reducedMotion.matches && barObserver) {
    document.querySelectorAll('#results .track').forEach((track, index) => {
      const bar = track.querySelector('.bar');
      bar.classList.add('reveal-ready');
      bar.style.setProperty('--reveal-delay', index * 45 + 'ms');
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
  const learnMore = document.querySelector('.learn-more');
  if (!reducedMotion.matches && textRevealObserver) {
    learnMore.classList.add('text-ready');
    textRevealObserver.observe(learnMore);
  }
  function refreshPageText(animate = true) {
    const pending = [];
    for (const root of [document.querySelector('main')]) {
      const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
      let node;
      while ((node = walker.nextNode())) {
        if (
          !node.textContent.trim() ||
          node.parentElement.closest('.text-swipe,.intro>p,.actions,.sr-only,svg,script,[aria-hidden="true"]')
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
      parts.forEach((part, index) => {
        if (part.start > cursor) fragment.append(node.textContent.slice(cursor, part.start));
        const span = document.createElement('span');
        span.className = 'text-swipe';
        span.textContent = node.textContent.slice(part.start, part.end);
        span.style.setProperty('--text-line-delay', Math.min(index, 8) * 150 + 'ms');
        if (animate && !reducedMotion.matches && textRevealObserver) {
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
    if (event.target.closest('.learn-more')) {
      learnMore.classList.remove('text-ready');
      textRevealObserver?.unobserve(learnMore);
    }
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
      if (learnMore.classList.contains('text-ready') && !learnMore.classList.contains('text-shown')) {
        textRevealObserver?.observe(learnMore);
      }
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
