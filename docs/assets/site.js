(() => {
  const root = document.documentElement;
  const language = root.lang || "en";
  const labels = {
    "pt-PT": {
      light: "Mudar para modo claro",
      dark: "Mudar para modo escuro",
      search: "Pesquisar a documentação",
      noResults: "Não foram encontrados resultados.",
      copy: "Copiar",
      copied: "Copiado",
      copyError: "Falha ao copiar",
      previous: "Artigo anterior",
      next: "Artigo seguinte",
      onThisPage: "Nesta página",
      documentation: "Documentação",
    },
    "pt-BR": {
      light: "Mudar para o tema claro",
      dark: "Mudar para o tema escuro",
      search: "Pesquisar na documentação",
      noResults: "Nenhum resultado encontrado.",
      copy: "Copiar",
      copied: "Copiado",
      copyError: "Falha ao copiar",
      previous: "Página anterior",
      next: "Próxima página",
      onThisPage: "Nesta página",
      documentation: "Documentação",
    },
    en: {
      light: "Switch to light mode",
      dark: "Switch to dark mode",
      search: "Search documentation",
      noResults: "No results found.",
      copy: "Copy",
      copied: "Copied",
      copyError: "Copy failed",
      previous: "Previous page",
      next: "Next page",
      onThisPage: "On this page",
      documentation: "Documentation",
    },
    "zh-CN": {
      light: "切换到浅色模式",
      dark: "切换到深色模式",
      search: "搜索文档",
      noResults: "没有找到结果。",
      copy: "复制",
      copied: "已复制",
      copyError: "复制失败",
      previous: "上一页",
      next: "下一页",
      onThisPage: "本页目录",
      documentation: "文档",
    },
  }[language] || {};
  const text = (key) => labels[key] || key;
  const pages = Array.from(document.querySelectorAll("[data-doc-page]"));
  const pageLinks = Array.from(document.querySelectorAll("[data-page-link]"));
  const toc = document.querySelector("#toc-list");
  const breadcrumbGroup = document.querySelector("#breadcrumb-group");
  const breadcrumbPage = document.querySelector("#breadcrumb-page");
  const previousLink = document.querySelector("#previous-page");
  const nextLink = document.querySelector("#next-page");
  const searchDialog = document.querySelector("#search-dialog");
  const searchInput = document.querySelector("#search-input");
  const searchResults = document.querySelector("#search-results");
  const heroSearchForm = document.querySelector("#hero-search-form");
  const heroSearchInput = document.querySelector("#hero-search-input");
  const themeButton = document.querySelector("#theme-toggle");
  const sidebar = document.querySelector("#docs-sidebar");
  const sidebarToggle = document.querySelector("#sidebar-toggle");
  const sidebarBackdrop = document.querySelector("#sidebar-backdrop");
  let activeResult = -1;
  let sectionObserver;

  const getStoredTheme = () => {
    try {
      return localStorage.getItem("paperpc-docs-theme");
    } catch {
      return null;
    }
  };

  const setTheme = (theme, save = true) => {
    root.dataset.theme = theme;
    if (themeButton) {
      const nextTheme = theme === "dark" ? "light" : "dark";
      themeButton.setAttribute("aria-label", text(nextTheme));
      themeButton.setAttribute("title", text(nextTheme));
      themeButton.setAttribute("aria-pressed", String(theme === "light"));
      themeButton.innerHTML = theme === "dark"
        ? '<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="4"></circle><path d="M12 2v2m0 16v2M4.93 4.93l1.42 1.42m11.3 11.3 1.42 1.42M2 12h2m16 0h2M4.93 19.07l1.42-1.42m11.3-11.3 1.42-1.42"></path></svg>'
        : '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M20.2 15.4A8.5 8.5 0 0 1 8.6 3.8 8.7 8.7 0 1 0 20.2 15.4Z"></path></svg>';
    }
    if (save) {
      try {
        localStorage.setItem("paperpc-docs-theme", theme);
      } catch {
        // The selected theme remains active for this page view.
      }
    }
  };

  const storedTheme = getStoredTheme();
  const systemTheme = window.matchMedia?.("(prefers-color-scheme: light)").matches ? "light" : "dark";
  setTheme(storedTheme === "light" || storedTheme === "dark" ? storedTheme : systemTheme, false);

  themeButton?.addEventListener("click", () => {
    setTheme(root.dataset.theme === "dark" ? "light" : "dark");
  });

  const selectedPage = () => {
    const hash = decodeURIComponent(window.location.hash.slice(1));
    const target = hash ? document.getElementById(hash) : null;
    return target?.matches("[data-doc-page]")
      ? target
      : target?.closest("[data-doc-page]") || document.querySelector("#overview");
  };

  const normalized = (value) => value
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLocaleLowerCase();

  const searchIndex = pages.map((page) => {
    const link = pageLinks.find((item) => item.dataset.pageLink === page.id);
    return {
      id: page.id,
      title: page.querySelector("h1")?.textContent.trim() || page.id,
      group: link?.dataset.group || text("documentation"),
      content: page.innerText.replace(/\s+/g, " ").trim(),
      normalized: normalized(`${page.innerText} ${link?.dataset.group || ""}`),
    };
  });

  const renderToc = (page) => {
    if (!toc) return;
    toc.replaceChildren();
    const headings = Array.from(page.querySelectorAll("h2[id], h3[id]"));
    headings.forEach((heading) => {
      const link = document.createElement("a");
      link.href = `#${heading.id}`;
      link.textContent = heading.textContent.trim();
      if (heading.tagName === "H3") link.className = "level-3";
      toc.append(link);
    });

    sectionObserver?.disconnect();
    if ("IntersectionObserver" in window) {
      sectionObserver = new IntersectionObserver((entries) => {
        const visible = entries
          .filter((entry) => entry.isIntersecting)
          .sort((a, b) => a.boundingClientRect.top - b.boundingClientRect.top);
        const currentId = visible[0]?.target.id;
        if (!currentId) return;
        toc.querySelectorAll("a").forEach((link) => {
          if (link.hash === `#${currentId}`) {
            link.setAttribute("aria-current", "location");
          } else {
            link.removeAttribute("aria-current");
          }
        });
      }, { rootMargin: "-100px 0px -70% 0px", threshold: 0 });
      headings.forEach((heading) => sectionObserver.observe(heading));
    }
  };

  const updatePager = (page) => {
    const index = pages.indexOf(page);
    const previous = pages[index - 1];
    const next = pages[index + 1];
    const setStep = (anchor, target, label, direction) => {
      if (!anchor) return;
      if (!target) {
        anchor.hidden = true;
        return;
      }
      anchor.hidden = false;
      anchor.href = `#${target.id}`;
      anchor.querySelector("span").textContent = label;
      anchor.querySelector("strong").textContent =
        pageLinks.find((link) => link.dataset.pageLink === target.id)?.textContent.trim() || target.id;
      anchor.classList.toggle("next", direction === "next");
    };
    setStep(previousLink, previous, text("previous"), "previous");
    setStep(nextLink, next, text("next"), "next");
  };

  const closeSidebar = () => {
    document.body.classList.remove("sidebar-open");
    sidebarToggle?.setAttribute("aria-expanded", "false");
  };

  const updatePage = (scrollToTarget = false) => {
    const page = selectedPage();
    if (!page) return;
    pages.forEach((item) => { item.hidden = item !== page; });
    pageLinks.forEach((link) => {
      if (link.dataset.pageLink === page.id) {
        link.setAttribute("aria-current", "page");
      } else {
        link.removeAttribute("aria-current");
      }
    });
    const activeLink = pageLinks.find((link) => link.dataset.pageLink === page.id);
    const group = activeLink?.dataset.group || text("documentation");
    if (breadcrumbGroup) breadcrumbGroup.textContent = group;
    if (breadcrumbPage) {
      breadcrumbPage.textContent = activeLink?.textContent.trim() || page.querySelector("h1")?.textContent.trim() || "";
    }
    renderToc(page);
    updatePager(page);
    closeSidebar();
    if (scrollToTarget) {
      requestAnimationFrame(() => {
        const target = document.getElementById(decodeURIComponent(window.location.hash.slice(1)));
        (target && target !== page ? target : page).scrollIntoView({ behavior: "smooth", block: "start" });
      });
    }
  };

  window.addEventListener("hashchange", () => updatePage(true));
  updatePage(false);

  sidebarToggle?.addEventListener("click", () => {
    const isOpen = document.body.classList.toggle("sidebar-open");
    sidebarToggle.setAttribute("aria-expanded", String(isOpen));
    if (isOpen) sidebar?.querySelector("a")?.focus();
  });
  sidebarBackdrop?.addEventListener("click", closeSidebar);
  sidebar?.addEventListener("click", (event) => {
    if (event.target.closest("a")) closeSidebar();
  });

  const makeSearchResult = (item, query) => {
    const result = document.createElement("a");
    result.className = "search-result";
    result.href = `#${item.id}`;
    result.setAttribute("role", "option");
    const category = document.createElement("span");
    category.className = "search-result-category";
    category.textContent = item.group;
    const title = document.createElement("span");
    title.className = "search-result-title";
    title.textContent = item.title;
    const snippet = document.createElement("span");
    snippet.className = "search-snippet";
    const matchIndex = normalized(item.content).indexOf(normalized(query));
    const start = Math.max(0, matchIndex - 70);
    snippet.textContent = `${start ? "… " : ""}${item.content.slice(start, start + 180)}${start + 180 < item.content.length ? " …" : ""}`;
    result.append(category, title, snippet);
    return result;
  };

  const renderSearch = () => {
    if (!searchResults || !searchInput) return;
    const query = searchInput.value.trim();
    searchResults.replaceChildren();
    activeResult = -1;
    if (!query) {
      searchResults.innerHTML = `<p class="search-empty">${text("search")}</p>`;
      return;
    }
    const matches = searchIndex
      .filter((item) => item.normalized.includes(normalized(query)))
      .slice(0, 12);
    if (!matches.length) {
      searchResults.innerHTML = `<p class="search-empty">${text("noResults")}</p>`;
      return;
    }
    matches.forEach((item) => searchResults.append(makeSearchResult(item, query)));
  };

  const openSearch = (query = "") => {
    if (!searchDialog || !searchInput) return;
    if (!searchDialog.open) searchDialog.showModal();
    searchInput.value = query;
    renderSearch();
    searchInput.focus();
    searchInput.select();
  };

  document.querySelector("#search-trigger")?.addEventListener("click", () => openSearch());
  heroSearchForm?.addEventListener("submit", (event) => {
    event.preventDefault();
    openSearch(heroSearchInput?.value || "");
  });
  heroSearchInput?.addEventListener("focus", () => {
    if (!searchDialog?.open) openSearch(heroSearchInput.value);
  });
  searchInput?.addEventListener("input", renderSearch);

  searchInput?.addEventListener("keydown", (event) => {
    const results = Array.from(searchResults?.querySelectorAll(".search-result") || []);
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!results.length) return;
      activeResult = event.key === "ArrowDown"
        ? (activeResult + 1) % results.length
        : (activeResult - 1 + results.length) % results.length;
      results.forEach((result, index) => {
        result.setAttribute("aria-selected", String(index === activeResult));
      });
      results[activeResult]?.scrollIntoView({ block: "nearest" });
    } else if (event.key === "Enter" && activeResult >= 0) {
      results[activeResult]?.click();
    }
  });

  searchDialog?.addEventListener("click", (event) => {
    if (event.target === searchDialog) searchDialog.close();
  });
  searchDialog?.addEventListener("click", (event) => {
    if (event.target.closest(".search-result")) searchDialog.close();
  });
  document.querySelector("#search-close")?.addEventListener("click", () => searchDialog?.close());
  document.addEventListener("keydown", (event) => {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      openSearch();
    }
    if (event.key === "Escape") {
      if (searchDialog?.open) searchDialog.close();
      closeSidebar();
    }
  });

  const highlightCode = (code, languageName) => {
    const source = code.textContent;
    const languageKey = languageName.toLowerCase();
    const keywords = languageKey === "lua"
      ? /\b(?:return|local|true|false|nil|function|if|then|else|end)\b/g
      : /\b(?:cargo|build|release|paperpc|config|validate|apply|ui|watch|help|version|if|then|fi)\b/g;
    const comments = languageKey === "lua" ? /--[^\n]*/g : /#[^\n]*/g;
    const tokens = /"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'|\b\d+(?:\.\d+)?\b/g;
    const pattern = new RegExp(`${comments.source}|${tokens.source}|${keywords.source}`, "g");
    const fragment = document.createDocumentFragment();
    let offset = 0;
    for (const match of source.matchAll(pattern)) {
      if (match.index > offset) fragment.append(document.createTextNode(source.slice(offset, match.index)));
      const token = match[0];
      const span = document.createElement("span");
      span.className = comments.test(token)
        ? "token-comment"
        : /^["']/.test(token)
          ? "token-string"
          : /^\d/.test(token)
            ? "token-number"
            : "token-keyword";
      comments.lastIndex = 0;
      span.textContent = token;
      fragment.append(span);
      offset = match.index + token.length;
    }
    if (offset < source.length) fragment.append(document.createTextNode(source.slice(offset)));
    code.replaceChildren(fragment);
  };

  document.querySelectorAll("pre").forEach((pre) => {
    const code = pre.querySelector("code");
    if (!code) return;
    const languageName = pre.dataset.language || "text";
    const toolbar = document.createElement("div");
    toolbar.className = "code-toolbar";
    const badge = document.createElement("span");
    badge.className = "code-language";
    badge.textContent = languageName;
    const button = document.createElement("button");
    button.className = "copy-button";
    button.type = "button";
    button.innerHTML = '<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="8" y="8" width="12" height="12" rx="2"></rect><path d="M16 8V5a1 1 0 0 0-1-1H5a1 1 0 0 0-1 1v10a1 1 0 0 0 1 1h3"></path></svg>';
    button.append(document.createTextNode(text("copy")));
    button.addEventListener("click", async () => {
      const codeText = code.innerText;
      try {
        if (navigator.clipboard?.writeText) {
          await navigator.clipboard.writeText(codeText);
        } else {
          const field = document.createElement("textarea");
          field.value = codeText;
          field.style.position = "fixed";
          field.style.opacity = "0";
          document.body.append(field);
          field.select();
          const copied = document.execCommand("copy");
          field.remove();
          if (!copied) throw new Error("Clipboard unavailable");
        }
        button.lastChild.textContent = text("copied");
      } catch {
        button.lastChild.textContent = text("copyError");
      }
      window.setTimeout(() => { button.lastChild.textContent = text("copy"); }, 1600);
    });
    toolbar.append(badge, button);
    pre.before(toolbar);
    highlightCode(code, languageName);
  });
})();
