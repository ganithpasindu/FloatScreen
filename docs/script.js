(() => {
  const API_URL = "https://api.github.com/repos/ganithpasindu/FloatScreen/releases/latest";
  const FALLBACK_URL = "https://github.com/ganithpasindu/FloatScreen/releases/latest";
  const LOADER_MIN_MS = 2000;
  const MOBILE_BREAKPOINT = 768;
  const loaderStart = performance.now();

  // ---- Reset to Top Only on True Re-Entry (Not After Downloads) ----
  if ("scrollRestoration" in history) {
    history.scrollRestoration = "manual";
  }
  let leftSite = false;
  let suppressResetUntil = 0;

  function resetToTop() {
    window.scrollTo(0, 0);
  }
  resetToTop();

  window.addEventListener("beforeunload", () => {
    leftSite = true;
  });

  window.addEventListener("pagehide", (e) => {
    if (e.persisted) leftSite = true;
  });

  window.addEventListener("pageshow", (e) => {
    if (performance.now() < suppressResetUntil) return;
    if (e.persisted && leftSite) {
      leftSite = false;
      resetToTop();
    }
  });

  // ---- Fast Section Jumps (Works Cleanly With Desktop Snap) ----
  document.querySelectorAll('a[href^="#stage-"]').forEach((link) => {
    link.addEventListener("click", (e) => {
      const targetId = link.getAttribute("href");
      const targetEl = targetId ? document.querySelector(targetId) : null;
      if (!targetEl) return;
      e.preventDefault();
      targetEl.scrollIntoView({ behavior: "auto", block: "start" });
      const stageName = targetEl.dataset.stage;
      if (stageName) setActiveStage(stageName);
    });
  });

  // ---- Brand Icon Fallback ----
  const brandIconImg = document.getElementById("brandIconImg");
  brandIconImg?.addEventListener("error", () => {
    brandIconImg.style.display = "none";
  });

  // ---- Loader Dismissal ----
  const loader = document.getElementById("loader");
  document.body.classList.add("loading");
  let loaderClosed = false;
  let loaderTimer = null;
  function closeLoader() {
    if (loaderClosed) return;
    loaderClosed = true;
    const wait = Math.max(0, LOADER_MIN_MS - (performance.now() - loaderStart));
    loaderTimer = setTimeout(() => {
      loader?.classList.add("done");
      document.body.classList.remove("loading");
      document.getElementById("stage-hero")?.classList.add("is-revealed");
    }, wait);
  }

  // ---- Mobile Drawer ----
  const menuBtn = document.getElementById("menuBtn");
  const drawer = document.getElementById("mobileDrawer");

  function setDrawerOpen(open) {
    menuBtn?.setAttribute("aria-expanded", String(open));
    drawer?.classList.toggle("open", open);
    drawer?.setAttribute("aria-hidden", String(!open));
    if (!open) menuBtn?.focus();
  }

  menuBtn?.addEventListener("click", () => {
    setDrawerOpen(!drawer?.classList.contains("open"));
  });

  drawer?.addEventListener("click", (e) => {
    if (e.target === drawer || e.target.closest(".drawer-link")) {
      setDrawerOpen(false);
    }
  });

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && drawer?.classList.contains("open")) {
      setDrawerOpen(false);
    }
  });

  // ---- OS Theme Sync ----
  const mediaQuery = window.matchMedia ? window.matchMedia("(prefers-color-scheme: dark)") : null;
  let isDark = mediaQuery ? mediaQuery.matches : true;
  let applySceneTheme = null;

  function syncOSTheme() {
    isDark = mediaQuery ? mediaQuery.matches : true;
    applySceneTheme?.(isDark);
  }
  syncOSTheme();
  mediaQuery?.addEventListener?.("change", syncOSTheme);

  // ---- Accordions ----
  document.querySelectorAll(".acc-trigger").forEach((btn) => {
    btn.addEventListener("click", () => {
      const item = btn.closest(".acc-item");
      const open = item.classList.toggle("open");
      btn.setAttribute("aria-expanded", String(open));
    });
  });

  // ---- Release Asset Metadata & In-Site Download (No GitHub Tab) ----
  const assetInfo = {
    pc: { url: FALLBACK_URL, name: "FloatScreen-Desktop.exe", size: 0, direct: false },
    apk: { url: FALLBACK_URL, name: "FloatScreen-Mobile.apk", size: 0, direct: false }
  };

  function triggerSamePageDownload(url, name) {
    suppressResetUntil = performance.now() + 6000;
    const a = document.createElement("a");
    a.href = url;
    a.download = name || "";
    a.rel = "noopener";
    document.body.appendChild(a);
    a.click();
    a.remove();
  }

  async function handleTrackedDownload(btn, kind, labelEl) {
    const info = assetInfo[kind];
    if (!info || btn.classList.contains("is-downloading")) return;

    suppressResetUntil = performance.now() + 12000;
    btn.classList.remove("is-done");
    btn.classList.add("is-downloading");
    btn.style.setProperty("--dl-pct", "0%");
    const defaultText = labelEl.textContent;
    labelEl.textContent = "Starting...";

    try {
      const res = await fetch(info.url, { mode: "cors" });
      if (!res.ok || !res.body) throw new Error(`HTTP ${res.status}`);

      const total = Number(res.headers.get("content-length")) || info.size || 0;
      const reader = res.body.getReader();
      const chunks = [];
      let received = 0;

      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        chunks.push(value);
        received += value.byteLength;

        if (total > 0) {
          const pct = Math.min(100, Math.round((received / total) * 100));
          btn.style.setProperty("--dl-pct", `${pct}%`);
          labelEl.textContent = `Downloading ${pct}%`;
        } else {
          btn.style.setProperty("--dl-pct", "60%");
          labelEl.textContent = "Downloading...";
        }
      }

      const blob = new Blob(chunks);
      const blobUrl = URL.createObjectURL(blob);
      triggerSamePageDownload(blobUrl, info.name);
      setTimeout(() => URL.revokeObjectURL(blobUrl), 8000);

      btn.style.setProperty("--dl-pct", "100%");
      btn.classList.remove("is-downloading");
      btn.classList.add("is-done");
      labelEl.textContent = "Downloaded";

      setTimeout(() => {
        btn.classList.remove("is-done");
        btn.style.setProperty("--dl-pct", "0%");
        labelEl.textContent = defaultText;
      }, 4000);
    } catch {
      triggerSamePageDownload(info.url, info.name);
      btn.classList.remove("is-downloading");
      btn.style.setProperty("--dl-pct", "100%");
      btn.classList.add("is-done");
      labelEl.textContent = "Downloaded";
      setTimeout(() => {
        btn.classList.remove("is-done");
        btn.style.setProperty("--dl-pct", "0%");
        labelEl.textContent = defaultText;
      }, 3000);
    }
  }

  const pcBtn = document.getElementById("pcDownloadBtn");
  const pcLabel = document.getElementById("pcBtnLabel");
  pcBtn?.addEventListener("click", (e) => {
    e.preventDefault();
    handleTrackedDownload(pcBtn, "pc", pcLabel);
  });

  const apkBtn = document.getElementById("apkDownloadBtn");
  const apkLabel = document.getElementById("apkBtnLabel");
  apkBtn?.addEventListener("click", (e) => {
    e.preventDefault();
    handleTrackedDownload(apkBtn, "apk", apkLabel);
  });

  // ---- Release Notes Split ----
  function fillList(id, items) {
    const ul = document.getElementById(id);
    if (!ul) return;
    const frag = document.createDocumentFragment();
    items.slice(0, 5).forEach((txt) => {
      const li = document.createElement("li");
      li.textContent = txt;
      frag.appendChild(li);
    });
    ul.replaceChildren(frag);
  }

  function splitReleaseNotes(md) {
    const driver = [];
    const pcApp = [];
    const mobile = [];
    let bucket = "pc";

    for (const raw of (md || "").split(/\r?\n/)) {
      const line = raw.trim();
      if (!line) continue;
      const lower = line.toLowerCase();
      if (/^#{1,3}\s+/.test(line)) {
        if (lower.includes("driver") || lower.includes("display")) bucket = "driver";
        else if (lower.includes("android") || lower.includes("mobile") || lower.includes("apk")) bucket = "mobile";
        else bucket = "pc";
        continue;
      }
      const m = line.match(/^[-*•]\s+(.+)/);
      if (!m) continue;
      const text = m[1].replace(/[*`]/g, "").trim();
      if (bucket === "driver") driver.push(text);
      else if (bucket === "mobile") mobile.push(text);
      else pcApp.push(text);
    }

    return {
      driver: driver.length ? driver : ["Custom Virtual Display Driver registration & stability improvements."],
      pcApp: pcApp.length ? pcApp : ["Desktop App display toggle & stream reliability updates."],
      mobile: mobile.length ? mobile : ["Android companion connection & UI refinements."]
    };
  }

  function pickPreferredAsset(assets, extRegex, preferredRegex) {
    const matches = assets.filter((a) => extRegex.test(a.name));
    if (!matches.length) return null;
    return matches.find((a) => preferredRegex.test(a.name)) || matches[0];
  }

  async function fetchRelease() {
    try {
      const res = await fetch(API_URL, { headers: { Accept: "application/vnd.github+json" } });
      if (!res.ok) throw new Error(String(res.status));
      const data = await res.json();
      const assets = Array.isArray(data.assets) ? data.assets : [];
      const exe = pickPreferredAsset(assets, /\.exe$/i, /(x64|win64|setup)/i);
      const apk = pickPreferredAsset(assets, /\.apk$/i, /(universal|arm64|release)/i);

      const pcHead = document.getElementById("pcReleaseHeading");
      if (pcHead && data.tag_name) pcHead.textContent = `After you download (${data.tag_name})`;

      const aboutLink = document.getElementById("aboutReleaseLink");
      if (aboutLink && data.html_url) aboutLink.href = data.html_url;

      const pcMeta = document.getElementById("pcMeta");
      if (exe && pcBtn) {
        assetInfo.pc = { url: exe.browser_download_url, name: exe.name, size: exe.size || 0, direct: true };
        pcBtn.href = exe.browser_download_url;
        pcBtn.setAttribute("download", exe.name);
        if (pcLabel) pcLabel.textContent = "Download for Windows";
        if (pcMeta) pcMeta.textContent = `${data.tag_name || "Latest"} • ${(exe.size / 1048576).toFixed(2)} MB • Display Driver + Control Center`;
      } else if (pcMeta) {
        pcMeta.textContent = "Latest Desktop build info unavailable.";
      }

      const apkMeta = document.getElementById("apkMeta");
      if (apk && apkBtn) {
        assetInfo.apk = { url: apk.browser_download_url, name: apk.name, size: apk.size || 0, direct: true };
        apkBtn.href = apk.browser_download_url;
        apkBtn.setAttribute("download", apk.name);
        if (apkLabel) apkLabel.textContent = "Download for Android";
        if (apkMeta) apkMeta.textContent = `${data.tag_name || "Latest"} • ${(apk.size / 1048576).toFixed(2)} MB • Companion App`;
      } else if (apkMeta) {
        apkMeta.textContent = "Latest Mobile build info unavailable.";
      }

      const notes = splitReleaseNotes(data.body || "");
      fillList("driverNewList", notes.driver);
      fillList("pcAppNewList", notes.pcApp);
      fillList("mobileNewList", notes.mobile);
    } catch {
      const pcMeta = document.getElementById("pcMeta");
      const apkMeta = document.getElementById("apkMeta");
      if (pcMeta) pcMeta.textContent = "Release info unavailable right now.";
      if (apkMeta) apkMeta.textContent = "Release info unavailable right now.";
      fillList("driverNewList", ["Custom display driver release notes available on GitHub."]);
      fillList("pcAppNewList", ["Desktop App release notes available on GitHub."]);
      fillList("mobileNewList", ["Android companion notes available on GitHub."]);
    }
  }
  fetchRelease();

  // ---- Scroll Progress, Aura & Repeatable Reveal (Free Scroll on Mobile) ----
  const progressBar = document.getElementById("scrollProgress");
  const auraLayer = document.getElementById("auraLayer");
  const stageEls = Array.from(document.querySelectorAll("[data-stage]"));
  const reducedMotion = window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  let isMobile = window.innerWidth < MOBILE_BREAKPOINT;
  let activeStage = "hero";
  let scrollRaf = 0;
  const stageRevealTimers = new Map();

  function clearRevealTimer(stageName) {
    const existing = stageRevealTimers.get(stageName);
    if (existing) {
      clearTimeout(existing);
      stageRevealTimers.delete(stageName);
    }
  }

  function hideInactiveStages(currentStage) {
    for (const el of stageEls) {
      const st = el.dataset.stage;
      if (st !== currentStage) {
        clearRevealTimer(st);
        el.classList.remove("is-revealed");
      }
    }
  }

  function scheduleStageReveal(el, stageName) {
    clearRevealTimer(stageName);
    if (reducedMotion) {
      el.classList.add("is-revealed");
      return;
    }
    el.classList.remove("is-revealed");
    const delay = stageName === "hero" ? 120 : (isMobile ? 320 : 280);
    const timer = setTimeout(() => {
      stageRevealTimers.delete(stageName);
      if (activeStage === stageName) {
        el.classList.add("is-revealed");
      }
    }, delay);
    stageRevealTimers.set(stageName, timer);
  }

  function setActiveStage(nextStage) {
    if (nextStage === activeStage) return;
    activeStage = nextStage;
    hideInactiveStages(activeStage);
    const activeEl = stageEls.find((el) => el.dataset.stage === activeStage);
    if (activeEl) scheduleStageReveal(activeEl, activeStage);
  }

  let mouseTargetX = 0, mouseTargetY = 0, mouseX = 0, mouseY = 0;
  window.addEventListener("pointermove", (e) => {
    if (isMobile) return;
    mouseTargetX = (e.clientX / window.innerWidth - 0.5) * 2;
    mouseTargetY = (e.clientY / window.innerHeight - 0.5) * 2;
  }, { passive: true });

  const ratios = new Map(stageEls.map((el) => [el.dataset.stage, 0]));
  if ("IntersectionObserver" in window) {
    const io = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const st = entry.target.dataset.stage;
          const r = entry.isIntersecting ? entry.intersectionRatio : 0;
          ratios.set(st, r);
          if (r === 0 && st !== activeStage) {
            clearRevealTimer(st);
            entry.target.classList.remove("is-revealed");
          }
        }
        let bestStage = activeStage;
        let bestRatio = -1;
        for (const [st, r] of ratios.entries()) {
          if (r > bestRatio) { bestRatio = r; bestStage = st; }
        }
        if (bestRatio > 0) setActiveStage(bestStage);
      },
      { threshold: [0, 0.25, 0.5, 0.75, 1] }
    );
    stageEls.forEach((el) => io.observe(el));
  } else {
    stageEls.forEach((el) => el.classList.add("is-revealed"));
  }

  function applyScrollVisuals() {
    scrollRaf = 0;
    const vh = window.innerHeight || 1;
    const max = Math.max(1, document.documentElement.scrollHeight - vh);
    const pct = Math.min(1, Math.max(0, window.scrollY / max));
    if (progressBar) progressBar.style.transform = `scaleX(${pct.toFixed(4)})`;

    if (auraLayer && !isMobile) {
      const x = (20 + pct * 60).toFixed(1);
      const y = (25 + Math.sin(pct * Math.PI * 2) * 20).toFixed(1);
      auraLayer.style.setProperty("--aura-x", `${x}%`);
      auraLayer.style.setProperty("--aura-y", `${y}%`);
    }
  }

  function onScroll() {
    if (!scrollRaf) scrollRaf = requestAnimationFrame(applyScrollVisuals);
  }
  window.addEventListener("scroll", onScroll, { passive: true });
  applyScrollVisuals();

  if (typeof THREE === "undefined") {
    closeLoader();
    return;
  }

  // ---- Canvas Textures (Ultra-Sharp phone.jpg on All Devices) ----
  const phonePortCanvas = document.createElement("canvas");
  phonePortCanvas.width = 1080;
  phonePortCanvas.height = 2400;
  const phonePortCtx = phonePortCanvas.getContext("2d");
  const phonePortTex = new THREE.CanvasTexture(phonePortCanvas);
  phonePortTex.generateMipmaps = true;
  phonePortTex.minFilter = THREE.LinearMipmapLinearFilter;
  phonePortTex.magFilter = THREE.LinearFilter;
  if (THREE.sRGBEncoding) phonePortTex.encoding = THREE.sRGBEncoding;

  function loadImage(src, onReady) {
    const img = new Image();
    const state = { img, loaded: false };
    img.onload = () => { state.loaded = true; onReady?.(state); };
    img.onerror = () => { state.loaded = false; };
    img.src = src;
    return state;
  }

  let lastScreenKey = "";
  const wallpaperState = loadImage("assets/wallpaper.jpg", () => { lastScreenKey = ""; });
  const monitorState = loadImage("assets/monitor.jpg", () => { lastScreenKey = ""; });
  const mobileState = loadImage("assets/phone.jpg", (st) => renderPortraitImage(st, isDark));

  function drawCoverImage(ctx, img, w, h) {
    const ir = img.width / img.height;
    const cr = w / h;
    let dw, dh, dx, dy;
    if (ir > cr) { dh = h; dw = h * ir; dx = (w - dw) / 2; dy = 0; }
    else { dw = w; dh = w / ir; dx = 0; dy = (h - dh) / 2; }
    ctx.drawImage(img, dx, dy, dw, dh);
  }

  function drawBgImageOrFallback(ctx, w, h, dark, state) {
    if (state.loaded) { drawCoverImage(ctx, state.img, w, h); return; }
    const bg = ctx.createLinearGradient(0, 0, w, h);
    if (dark) { bg.addColorStop(0, "#051a17"); bg.addColorStop(0.5, "#064e3b"); bg.addColorStop(1, "#0b3b5a"); }
    else { bg.addColorStop(0, "#d1fae5"); bg.addColorStop(0.5, "#6ee7b7"); bg.addColorStop(1, "#bae6fd"); }
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, w, h);
  }

  function renderPortraitImage(state, dark) {
    phonePortCtx.imageSmoothingEnabled = true;
    phonePortCtx.imageSmoothingQuality = "high";
    drawBgImageOrFallback(phonePortCtx, phonePortCanvas.width, phonePortCanvas.height, dark, state);
    phonePortTex.needsUpdate = true;
  }

  function createNormalizedRoundedRectGeo(w, h, r, segs = 14) {
    const s = new THREE.Shape();
    const x = -w / 2, y = -h / 2;
    s.moveTo(x + r, y);
    s.lineTo(x + w - r, y);
    s.quadraticCurveTo(x + w, y, x + w, y + r);
    s.lineTo(x + w, y + h - r);
    s.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
    s.lineTo(x + r, y + h);
    s.quadraticCurveTo(x, y + h, x, y + h - r);
    s.lineTo(x, y + r);
    s.quadraticCurveTo(x, y, x + r, y);
    const geo = new THREE.ShapeGeometry(s, segs);
    const pos = geo.attributes.position;
    const uv = new Float32Array(pos.count * 2);
    for (let i = 0; i < pos.count; i++) {
      uv[i * 2] = (pos.getX(i) + w / 2) / w;
      uv[i * 2 + 1] = (pos.getY(i) + h / 2) / h;
    }
    geo.setAttribute("uv", new THREE.BufferAttribute(uv, 2));
    return geo;
  }

  function roundRectPath(ctx, x, y, w, h, r) {
    ctx.beginPath();
    ctx.moveTo(x + r, y);
    ctx.lineTo(x + w - r, y);
    ctx.quadraticCurveTo(x + w, y, x + w, y + r);
    ctx.lineTo(x + w, y + h - r);
    ctx.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
    ctx.lineTo(x + r, y + h);
    ctx.quadraticCurveTo(x, y + h, x, y + h - r);
    ctx.lineTo(x, y + r);
    ctx.quadraticCurveTo(x, y, x + r, y);
    ctx.closePath();
  }

  function drawAppWindow(ctx, x, y, w, h, dark) {
    ctx.save();
    ctx.fillStyle = dark ? "rgba(10, 18, 24, 0.94)" : "rgba(255, 255, 255, 0.96)";
    ctx.strokeStyle = dark ? "rgba(52, 211, 153, 0.78)" : "rgba(5, 150, 105, 0.65)";
    ctx.lineWidth = 3;
    roundRectPath(ctx, x, y, w, h, 14);
    ctx.fill();
    ctx.stroke();

    const barH = 34;
    ctx.fillStyle = dark ? "rgba(255, 255, 255, 0.06)" : "rgba(15, 23, 42, 0.06)";
    roundRectPath(ctx, x + 2, y + 2, w - 4, barH, 12);
    ctx.fill();

    ctx.fillStyle = dark ? "#e2e8f0" : "#0f172a";
    ctx.font = "600 15px system-ui, sans-serif";
    ctx.fillText("FloatScreen", x + 15, y + 24);

    const bodyY = y + barH + 12;
    const bodyH = h - barH - 24;
    const sideW = Math.round(w * 0.28);
    ctx.fillStyle = dark ? "rgba(255,255,255,0.06)" : "rgba(15,23,42,0.05)";
    roundRectPath(ctx, x + 12, bodyY, sideW, bodyH, 10);
    ctx.fill();

    ctx.fillStyle = "#10b981";
    roundRectPath(ctx, x + 20, bodyY + 14, sideW - 16, 10, 5);
    ctx.fill();

    const mainX = x + 22 + sideW;
    const mainW = w - sideW - 34;
    ctx.fillStyle = dark ? "rgba(16,185,129,0.14)" : "rgba(5,150,105,0.12)";
    roundRectPath(ctx, mainX, bodyY, mainW, bodyH * 0.56, 10);
    ctx.fill();

    ctx.fillStyle = dark ? "#34d399" : "#059669";
    ctx.font = "700 16px system-ui, sans-serif";
    ctx.fillText("Connected", mainX + 16, bodyY + 34);

    ctx.fillStyle = dark ? "rgba(56,189,248,0.18)" : "rgba(2,132,199,0.14)";
    roundRectPath(ctx, mainX, bodyY + bodyH * 0.66, mainW, bodyH * 0.34, 10);
    ctx.fill();
    ctx.restore();
  }

  const monCanvas = document.createElement("canvas");
  monCanvas.width = isMobile ? 512 : 1536;
  monCanvas.height = isMobile ? 204 : 612;
  const monCtx = monCanvas.getContext("2d");
  const monTex = new THREE.CanvasTexture(monCanvas);
  monTex.minFilter = THREE.LinearFilter;
  monTex.magFilter = THREE.LinearFilter;
  if (THREE.sRGBEncoding) monTex.encoding = THREE.sRGBEncoding;

  const phoneLandCanvas = document.createElement("canvas");
  phoneLandCanvas.width = isMobile ? 384 : 1024;
  phoneLandCanvas.height = isMobile ? 192 : 512;
  const phoneLandCtx = phoneLandCanvas.getContext("2d");
  const phoneLandTex = new THREE.CanvasTexture(phoneLandCanvas);
  phoneLandTex.minFilter = THREE.LinearFilter;
  phoneLandTex.magFilter = THREE.LinearFilter;
  if (THREE.sRGBEncoding) phoneLandTex.encoding = THREE.sRGBEncoding;

  function updateScreens(pingPongPos, inHero, inPc) {
    if (inHero <= 0.02 && inPc <= 0.02) return;
    const step = isMobile ? 24 : 160;
    const qPos = Math.round(pingPongPos * step) / step;
    const qHero = Math.round(inHero * 25) / 25;
    const qPc = Math.round(inPc * 25) / 25;
    const key = `${isDark ? 1 : 0}|${isMobile ? 1 : 0}|${qPos}|${qHero}|${qPc}`;
    if (key === lastScreenKey) return;
    lastScreenKey = key;

    const sx = monCanvas.width / 1024;
    const sy = monCanvas.height / 408;
    const px = phoneLandCanvas.width / 768;
    const py = phoneLandCanvas.height / 384;

    monCtx.fillStyle = isDark ? "#071014" : "#eaf2f0";
    monCtx.fillRect(0, 0, monCanvas.width, monCanvas.height);
    if (qHero > 0.02) {
      monCtx.save();
      monCtx.globalAlpha = qHero;
      drawBgImageOrFallback(monCtx, monCanvas.width, monCanvas.height, isDark, wallpaperState);
      monCtx.restore();
    }
    if (qPc > 0.02) {
      monCtx.save();
      monCtx.globalAlpha = qPc * 0.9;
      drawBgImageOrFallback(monCtx, monCanvas.width, monCanvas.height, isDark, monitorState);
      monCtx.restore();
    }

    phoneLandCtx.fillStyle = isDark ? "#071014" : "#eaf2f0";
    phoneLandCtx.fillRect(0, 0, phoneLandCanvas.width, phoneLandCanvas.height);
    if (qHero > 0.02) {
      phoneLandCtx.save();
      phoneLandCtx.globalAlpha = qHero;
      drawBgImageOrFallback(phoneLandCtx, phoneLandCanvas.width, phoneLandCanvas.height, isDark, wallpaperState);
      phoneLandCtx.restore();

      const monW = 380, monH = 216;
      const phoneW = 340, phoneH = 196;
      if (isMobile) {
        const monCenterY = (408 - monH) / 2;
        const monExitY = 408 + 8;
        const phoneEnterY = -phoneH - 8;
        const phoneCenterY = (384 - phoneH) / 2;
        monCtx.save();
        monCtx.scale(sx, sy);
        drawAppWindow(monCtx, (1024 - monW) / 2, monCenterY + qPos * (monExitY - monCenterY), monW, monH, isDark);
        monCtx.restore();
        phoneLandCtx.save();
        phoneLandCtx.scale(px, py);
        drawAppWindow(phoneLandCtx, (768 - phoneW) / 2, phoneEnterY + qPos * (phoneCenterY - phoneEnterY), phoneW, phoneH, isDark);
        phoneLandCtx.restore();
      } else {
        const monCenterX = (1024 - monW) / 2;
        const monExitX = 1024 + 8;
        const phoneEnterX = -phoneW - 8;
        const phoneCenterX = (768 - phoneW) / 2;
        monCtx.save();
        monCtx.scale(sx, sy);
        drawAppWindow(monCtx, monCenterX + qPos * (monExitX - monCenterX), (408 - monH) / 2, monW, monH, isDark);
        monCtx.restore();
        phoneLandCtx.save();
        phoneLandCtx.scale(px, py);
        drawAppWindow(phoneLandCtx, phoneEnterX + qPos * (phoneCenterX - phoneEnterX), (384 - phoneH) / 2, phoneW, phoneH, isDark);
        phoneLandCtx.restore();
      }
    }

    monTex.needsUpdate = true;
    phoneLandTex.needsUpdate = true;
  }

  // ---- Three.js Scene (All 3D Objects Kept, Extra PC Detail, Sharp phone.jpg) ----
  const canvas = document.getElementById("webgl-canvas");
  const renderer = new THREE.WebGLRenderer({ canvas, antialias: !isMobile, alpha: true, powerPreference: isMobile ? "low-power" : "high-performance" });
  const maxAniso = renderer.capabilities?.getMaxAnisotropy ? renderer.capabilities.getMaxAnisotropy() : 4;
  phonePortTex.anisotropy = maxAniso;

  function getTargetPixelRatio() {
    const native = Math.min(window.devicePixelRatio || 1, 2.5);
    if (!isMobile) return native;
    return activeStage === "android" ? Math.min(native, 2) : 1;
  }

  let currentPixelRatio = getTargetPixelRatio();
  renderer.setPixelRatio(currentPixelRatio);
  renderer.setSize(window.innerWidth, window.innerHeight);

  const scene = new THREE.Scene();
  const camera = new THREE.PerspectiveCamera(42, window.innerWidth / window.innerHeight, 0.1, 80);
  camera.position.set(0, 0, 10.6);

  scene.add(new THREE.AmbientLight(0xffffff, isMobile ? 0.95 : 1.05));
  const key = new THREE.DirectionalLight(0x10b981, isMobile ? 2.0 : 2.5);
  key.position.set(-5, 4, 6);
  const rim = new THREE.PointLight(0x38bdf8, isMobile ? 2.4 : 3.2, 26);
  rim.position.set(5, 2, 5);
  const backRim = new THREE.PointLight(0x8b5cf6, 1.8, 28);
  backRim.position.set(0, -3, -5);
  scene.add(key, rim);
  if (!isMobile) scene.add(backRim);

  function roundedShape(w, h, r) {
    const s = new THREE.Shape();
    const x = -w / 2, y = -h / 2;
    s.moveTo(x + r, y);
    s.lineTo(x + w - r, y);
    s.quadraticCurveTo(x + w, y, x + w, y + r);
    s.lineTo(x + w, y + h - r);
    s.quadraticCurveTo(x + w, y + h, x + w - r, y + h);
    s.lineTo(x + r, y + h);
    s.quadraticCurveTo(x, y + h, x, y + h - r);
    s.lineTo(x, y + r);
    s.quadraticCurveTo(x, y, x + r, y);
    return s;
  }

  const frameMat = isMobile
    ? new THREE.MeshBasicMaterial({ color: 0x243845 })
    : new THREE.MeshPhysicalMaterial({ color: 0x1b2b36, metalness: 0.78, roughness: 0.22, clearcoat: 0.95 });

  const bevelOpts = isMobile
    ? { depth: 0.045, bevelEnabled: false }
    : { depth: 0.055, bevelEnabled: true, bevelThickness: 0.012, bevelSize: 0.012, bevelSegments: 4 };
  const curveSegs = isMobile ? 6 : 20;

  // Monitor
  const monGroup = new THREE.Group();
  const monBezel = new THREE.Mesh(new THREE.ExtrudeGeometry(roundedShape(6.08, 2.46, 0.14), bevelOpts), frameMat);
  const monScreen = new THREE.Mesh(createNormalizedRoundedRectGeo(6.02, 2.40, 0.12, curveSegs), new THREE.MeshBasicMaterial({ map: monTex }));
  monScreen.position.z = 0.072;
  const standNeck = new THREE.Mesh(new THREE.BoxGeometry(0.12, 0.40, 0.05), frameMat);
  standNeck.position.set(0, -1.42, -0.03);
  const standBase = new THREE.Mesh(new THREE.ExtrudeGeometry(roundedShape(1.85, 0.32, 0.05), { depth: 0.025, bevelEnabled: false }), frameMat);
  standBase.rotation.x = Math.PI / 2;
  standBase.position.set(0, -1.64, -0.01);
  monGroup.add(monBezel, monScreen, standNeck, standBase);
  scene.add(monGroup);

  // Landscape Phone
  const phoneLandGroup = new THREE.Group();
  const phoneLandBody = new THREE.Mesh(new THREE.ExtrudeGeometry(roundedShape(3.27, 1.61, 0.20), bevelOpts), frameMat);
  const phoneLandScreen = new THREE.Mesh(createNormalizedRoundedRectGeo(3.22, 1.56, 0.18, curveSegs), new THREE.MeshBasicMaterial({ map: phoneLandTex }));
  phoneLandScreen.position.z = 0.068;
  phoneLandGroup.add(phoneLandBody, phoneLandScreen);
  scene.add(phoneLandGroup);

  // Portrait Phone
  const phonePortGroup = new THREE.Group();
  const phonePortBody = new THREE.Mesh(new THREE.ExtrudeGeometry(roundedShape(2.04, 4.46, 0.26), bevelOpts), frameMat);
  const phonePortScreen = new THREE.Mesh(createNormalizedRoundedRectGeo(1.98, 4.40, 0.24, curveSegs), new THREE.MeshBasicMaterial({ map: phonePortTex }));
  phonePortScreen.position.z = 0.072;
  phonePortGroup.add(phonePortBody, phonePortScreen);
  phonePortGroup.visible = false;
  scene.add(phonePortGroup);

  // PC-Only Extra 3D Props + Ambient Particle Field
  const pcExtrasGroup = new THREE.Group();
  const ringMatA = new THREE.MeshBasicMaterial({ color: 0x10b981, transparent: true, opacity: 0.30 });
  const ringMatB = new THREE.MeshBasicMaterial({ color: 0x38bdf8, transparent: true, opacity: 0.28 });
  const ringMatC = new THREE.MeshBasicMaterial({ color: 0x8b5cf6, transparent: true, opacity: 0.22 });
  const wifiRing1 = new THREE.Mesh(new THREE.TorusGeometry(1.3, 0.022, 12, 64), ringMatA);
  wifiRing1.position.set(0.7, 0.1, -1.6);
  wifiRing1.rotation.y = -0.32;
  const wifiRing2 = new THREE.Mesh(new THREE.TorusGeometry(2.0, 0.016, 12, 64), ringMatB);
  wifiRing2.position.set(0.7, 0.1, -1.6);
  wifiRing2.rotation.y = -0.32;
  const wifiRing3 = new THREE.Mesh(new THREE.TorusGeometry(2.75, 0.012, 10, 64), ringMatC);
  wifiRing3.position.set(0.7, 0.1, -2.0);
  wifiRing3.rotation.set(0.45, -0.32, 0.2);

  const nodeGeo = new THREE.OctahedronGeometry(0.2, 1);
  const nodeMat = new THREE.MeshBasicMaterial({ color: 0x34d399, wireframe: true, transparent: true, opacity: 0.65 });
  const nodePositions = [
    [-5.3, 2.0, -2.2],
    [5.3, 1.85, -2.0],
    [-5.0, -2.05, -2.4],
    [5.1, -1.95, -2.1],
    [0.0, 3.1, -2.8],
    [0.0, -3.1, -2.8]
  ];
  const nodeMeshes = nodePositions.map(([x, y, z]) => {
    const m = new THREE.Mesh(nodeGeo, nodeMat);
    m.position.set(x, y, z);
    pcExtrasGroup.add(m);
    return m;
  });

  const particleCount = 140;
  const pPositions = new Float32Array(particleCount * 3);
  for (let i = 0; i < particleCount; i++) {
    pPositions[i * 3] = (Math.random() - 0.5) * 18;
    pPositions[i * 3 + 1] = (Math.random() - 0.5) * 11;
    pPositions[i * 3 + 2] = -1.5 - Math.random() * 9;
  }
  const pGeo = new THREE.BufferGeometry();
  pGeo.setAttribute("position", new THREE.BufferAttribute(pPositions, 3));
  const pMat = new THREE.PointsMaterial({ color: 0x38bdf8, size: 0.065, transparent: true, opacity: 0.55 });
  const pcParticles = new THREE.Points(pGeo, pMat);

  pcExtrasGroup.add(wifiRing1, wifiRing2, wifiRing3, pcParticles);
  pcExtrasGroup.visible = false;
  scene.add(pcExtrasGroup);

  const pcCoreGroup = new THREE.Group();
  const coreMeshMat = new THREE.MeshBasicMaterial({ color: 0x10b981, wireframe: true, transparent: true, opacity: 0.45 });
  const coreRingMat = new THREE.MeshBasicMaterial({ color: 0x38bdf8, transparent: true, opacity: 0.48 });
  const coreMesh = new THREE.Mesh(new THREE.IcosahedronGeometry(2.5, 1), coreMeshMat);
  const coreRing = new THREE.Mesh(new THREE.TorusGeometry(3.65, 0.03, 8, 36), coreRingMat);
  coreRing.rotation.x = Math.PI * 0.36;
  pcCoreGroup.add(coreMesh, coreRing);
  pcCoreGroup.visible = false;
  scene.add(pcCoreGroup);

  const mobileKnotGroup = new THREE.Group();
  const knotMeshMat = new THREE.MeshBasicMaterial({ color: 0x38bdf8, wireframe: true, transparent: true, opacity: 0.42 });
  const knotMesh = new THREE.Mesh(new THREE.TorusKnotGeometry(2.2, 0.44, isMobile ? 36 : 72, 8), knotMeshMat);
  mobileKnotGroup.add(knotMesh);
  mobileKnotGroup.visible = false;
  scene.add(mobileKnotGroup);

  const aboutModelGroup = new THREE.Group();
  const aboutOctMat = new THREE.MeshBasicMaterial({ color: 0x10b981, wireframe: true, transparent: true, opacity: 0.48 });
  const aboutGyroOuterMat = new THREE.MeshBasicMaterial({ color: 0x38bdf8, transparent: true, opacity: 0.42 });
  const aboutGyroInnerMat = new THREE.MeshBasicMaterial({ color: 0x8b5cf6, transparent: true, opacity: 0.35 });
  const aboutOct = new THREE.Mesh(new THREE.OctahedronGeometry(2.15, 0), aboutOctMat);
  const aboutGyroOuter = new THREE.Mesh(new THREE.TorusGeometry(3.35, 0.032, 8, 36), aboutGyroOuterMat);
  const aboutGyroInner = new THREE.Mesh(new THREE.TorusGeometry(2.75, 0.024, 8, 36), aboutGyroInnerMat);
  aboutGyroInner.rotation.y = Math.PI * 0.45;
  aboutModelGroup.add(aboutOct, aboutGyroOuter, aboutGyroInner);
  aboutModelGroup.visible = false;
  scene.add(aboutModelGroup);

  applySceneTheme = (dark) => {
    lastScreenKey = "";
    frameMat.color.setHex(dark ? 0x243845 : 0xdbe5ec);
    renderPortraitImage(mobileState, dark);
  };
  applySceneTheme(isDark);

  const lerp = (a, b, t) => a + (b - a) * t;
  const weights = { hero: 1, pc: 0, pcDetails: 0, android: 0, androidDetails: 0, about: 0 };
  const clock = new THREE.Clock();
  let rafId = 0;
  let lastFrameTime = 0;

  function animate(now = 0) {
    if (document.hidden) { rafId = 0; return; }
    rafId = requestAnimationFrame(animate);

    if (isMobile && now - lastFrameTime < 33) return;
    lastFrameTime = now;

    const desiredDpr = getTargetPixelRatio();
    if (Math.abs(desiredDpr - currentPixelRatio) > 0.05) {
      currentPixelRatio = desiredDpr;
      renderer.setPixelRatio(currentPixelRatio);
      renderer.setSize(window.innerWidth, window.innerHeight);
    }

    const dt = Math.min(clock.getDelta(), 0.05);
    const t = clock.elapsedTime;
    const speed = reducedMotion ? 1 : Math.min(1, dt * 6.5);

    for (const k of Object.keys(weights)) {
      weights[k] = lerp(weights[k], activeStage === k ? 1 : 0, speed);
    }

    const heroTiltWeight = isMobile ? 0 : weights.hero;
    mouseX = lerp(mouseX, mouseTargetX * heroTiltWeight, Math.min(1, dt * 5));
    mouseY = lerp(mouseY, mouseTargetY * heroTiltWeight, Math.min(1, dt * 5));

    const pingPongPos = 0.5 - 0.5 * Math.cos(t * 2.2);
    updateScreens(pingPongPos, weights.hero, weights.pc);

    // PC-Only Extra Props + Particles
    pcExtrasGroup.visible = !isMobile && weights.hero > 0.05;
    if (pcExtrasGroup.visible) {
      wifiRing1.scale.setScalar(1 + Math.sin(t * 2.4) * 0.08);
      wifiRing2.scale.setScalar(1 + Math.cos(t * 2.4) * 0.06);
      wifiRing3.rotation.z = t * 0.14;
      pcParticles.rotation.y = t * 0.045;
      nodeMeshes.forEach((m, i) => {
        m.rotation.y = t * (0.4 + i * 0.08);
        m.rotation.x = t * 0.25;
      });
    }

    // Monitor
    const monW = Math.max(weights.hero, weights.pc);
    monGroup.visible = monW > 0.02;
    if (monGroup.visible) {
      const pcRatio = weights.pc / Math.max(0.001, monW);
      const heroMonScale = isMobile ? 0.62 : 1.24;
      const pcMonScale = isMobile ? 1.06 : 2.12;
      monGroup.position.set(
        lerp(isMobile ? 0 : -2.25, 0, pcRatio),
        lerp(isMobile ? 1.12 : -0.15, 0.14, pcRatio) + Math.sin(t * 1.1) * 0.025,
        lerp(-4.5, 1.4, monW)
      );
      monGroup.scale.setScalar(Math.max(0.01, lerp(heroMonScale, pcMonScale, pcRatio) * (0.72 + 0.28 * monW)));
      monGroup.rotation.y = lerp(isMobile ? 0 : 0.14, 0, pcRatio) + mouseX * 0.22;
      monGroup.rotation.x = mouseY * 0.12;
    }

    // Landscape Phone
    phoneLandGroup.visible = weights.hero > 0.02;
    if (phoneLandGroup.visible) {
      const heroPhoneScale = isMobile ? 0.92 : 1.16;
      phoneLandGroup.position.set(
        isMobile ? 0 : 3.7,
        (isMobile ? -0.92 : -0.22) + Math.cos(t * 1.3) * 0.025,
        lerp(-4.5, 0.45, weights.hero)
      );
      phoneLandGroup.scale.setScalar(Math.max(0.01, heroPhoneScale * (0.65 + 0.35 * weights.hero)));
      phoneLandGroup.rotation.y = (isMobile ? 0 : -0.18) + mouseX * 0.28;
      phoneLandGroup.rotation.x = mouseY * 0.15;
    }

    // Portrait Phone
    phonePortGroup.visible = weights.android > 0.02;
    if (phonePortGroup.visible) {
      const e = weights.android;
      const targetScale = isMobile ? 1.08 : 1.34;
      phonePortGroup.position.set(
        lerp(3.6, 0, e),
        lerp(-2.2, 0.42, e) + Math.cos(t * 1.2) * 0.025,
        lerp(-5.0, 1.2, e)
      );
      phonePortGroup.scale.setScalar(Math.max(0.01, lerp(0.3, targetScale, e)));
      phonePortGroup.rotation.y = (1 - e) * Math.PI * 1.1;
    }

    pcCoreGroup.visible = weights.pcDetails > 0.02;
    if (pcCoreGroup.visible) {
      const e = weights.pcDetails;
      pcCoreGroup.scale.setScalar(Math.max(0.01, lerp(0.25, isMobile ? 1.08 : 1.38, e)));
      pcCoreGroup.position.set(isMobile ? 0 : 1.6, 0, lerp(-5.5, -1.4, e));
      coreMeshMat.opacity = 0.45 * e;
      coreRingMat.opacity = 0.48 * e;
      coreMesh.rotation.y = t * 0.25;
      coreMesh.rotation.x = t * 0.15;
      coreRing.rotation.z = t * 0.3;
    }

    mobileKnotGroup.visible = weights.androidDetails > 0.02;
    if (mobileKnotGroup.visible) {
      const e = weights.androidDetails;
      mobileKnotGroup.scale.setScalar(Math.max(0.01, lerp(0.25, isMobile ? 1.08 : 1.38, e)));
      mobileKnotGroup.position.set(isMobile ? 0 : -1.6, 0, lerp(-5.5, -1.4, e));
      knotMeshMat.opacity = 0.42 * e;
      knotMesh.rotation.x = t * 0.22;
      knotMesh.rotation.y = t * 0.18;
    }

    aboutModelGroup.visible = weights.about > 0.02;
    if (aboutModelGroup.visible) {
      const e = weights.about;
      aboutModelGroup.scale.setScalar(Math.max(0.01, lerp(0.25, isMobile ? 1.02 : 1.30, e)));
      aboutModelGroup.position.set(isMobile ? 0 : 2.1, 0.1, lerp(-5.5, -1.5, e));
      aboutOctMat.opacity = 0.48 * e;
      aboutGyroOuterMat.opacity = 0.42 * e;
      aboutGyroInnerMat.opacity = 0.35 * e;
      aboutOct.rotation.y = t * 0.28;
      aboutOct.rotation.x = t * 0.19;
      aboutGyroOuter.rotation.x = t * 0.22;
      aboutGyroInner.rotation.z = -t * 0.26;
    }

    renderer.render(scene, camera);
  }

  document.addEventListener("visibilitychange", () => {
    if (!document.hidden && !rafId) {
      clock.getDelta();
      animate();
    }
  });

  closeLoader();
  animate();

  window.addEventListener("resize", () => {
    isMobile = window.innerWidth < MOBILE_BREAKPOINT;
    lastScreenKey = "";
    camera.aspect = window.innerWidth / window.innerHeight;
    camera.updateProjectionMatrix();
    currentPixelRatio = getTargetPixelRatio();
    renderer.setPixelRatio(currentPixelRatio);
    renderer.setSize(window.innerWidth, window.innerHeight);
    onScroll();
  }, { passive: true });

  window.addEventListener("pagehide", () => {
    if (loaderTimer) clearTimeout(loaderTimer);
    if (rafId) cancelAnimationFrame(rafId);
    stageRevealTimers.forEach((timer) => clearTimeout(timer));
    monTex.dispose();
    phoneLandTex.dispose();
    phonePortTex.dispose();
    renderer.dispose();
  });
})();
