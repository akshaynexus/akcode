// Dotted halftone horizon planet & interactive screenshot lightbox.
// Visual aesthetic adapted from Better T3 (https://better-t3.paolo.sh) by Paolo Auletta, MIT License.

(function () {
  const RELEASE = "personal-0.1.18-fork.3";

  // 1. One-shot halftone planet canvas (no continuous animation loop / zero GPU spin)
  function drawPlanet(canvas) {
    const dpr = Math.min(window.devicePixelRatio || 1, 2);
    const rect = canvas.getBoundingClientRect();
    const w = Math.max(1, Math.floor(rect.width));
    const h = Math.max(1, Math.floor(rect.height));
    canvas.width = Math.floor(w * dpr);
    canvas.height = Math.floor(h * dpr);
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.scale(dpr, dpr);
    ctx.clearRect(0, 0, w, h);

    const topRatio = Number(canvas.dataset.top || "0.42");
    const radius = Math.max(w * 0.68, 520);
    const cx = w * 0.5;
    const cy = h * topRatio + radius;
    const step = w < 640 ? 7 : 8;

    for (let y = Math.max(0, Math.floor(cy - radius - 24)); y < h; y += step) {
      for (let x = 0; x < w; x += step) {
        const dx = x - cx;
        const dy = y - cy;
        const dist = Math.hypot(dx, dy);
        if (dist > radius + 12) continue;
        const rim = Math.max(0, 1 - Math.abs(dist - radius) / 96);
        const inside = dist < radius ? Math.max(0, 1 - (radius - dist) / (radius * 0.34)) : 0;
        const glow = Math.max(rim * 0.9, inside * 0.42);
        if (glow < 0.06) continue;
        // Subtle deterministic dither
        const hash = ((x * 73856093) ^ (y * 19349663)) & 255;
        if (hash / 255 > glow * 1.18) continue;
        const alpha = Math.min(0.68, glow * 0.58);
        const size = glow > 0.55 ? 2 : 1.5;
        ctx.fillStyle = `rgba(218, 224, 236, ${alpha.toFixed(3)})`;
        ctx.fillRect(x, y, size, size);
      }
    }
  }

  function renderAllPlanets() {
    document.querySelectorAll("canvas.planet").forEach(drawPlanet);
  }
  renderAllPlanets();
  let resizeTimer = 0;
  window.addEventListener("resize", () => {
    window.clearTimeout(resizeTimer);
    resizeTimer = window.setTimeout(renderAllPlanets, 120);
  });

  // 2. Copy command buttons
  document.querySelectorAll("[data-copy]").forEach((btn) => {
    btn.addEventListener("click", async () => {
      const text = btn.getAttribute("data-copy") || "";
      try {
        await navigator.clipboard.writeText(text);
        const prev = btn.textContent;
        btn.textContent = "Copied!";
        setTimeout(() => {
          btn.textContent = prev;
        }, 1600);
      } catch {
        // Fallback ignore if clipboard unavailable
      }
    });
  });

  // 3. Category filter pills
  const filterBtns = Array.from(document.querySelectorAll(".filter-btn"));
  const cards = Array.from(document.querySelectorAll(".gallery .card"));
  filterBtns.forEach((btn) => {
    btn.addEventListener("click", () => {
      const cat = btn.dataset.filter || "all";
      filterBtns.forEach((b) => b.setAttribute("aria-pressed", String(b === btn)));
      cards.forEach((card) => {
        const match = cat === "all" || (card.dataset.category || "").split(" ").includes(cat);
        card.hidden = !match;
      });
    });
  });

  // 4. Fullscreen Lightbox (desktop keyboard + mobile swipe)
  const lb = document.getElementById("lightbox");
  const lbImg = document.getElementById("lb-img");
  const lbTitle = document.getElementById("lb-title");
  const lbCount = document.getElementById("lb-count");
  const lbCaption = document.getElementById("lb-caption");
  const lbRaw = document.getElementById("lb-raw");
  const lbPrev = document.getElementById("lb-prev");
  const lbNext = document.getElementById("lb-next");
  const lbClose = document.getElementById("lb-close");

  let activeItems = [];
  let activeIndex = 0;

  function collectItems() {
    const list = [];
    const heroImg = document.querySelector(".shot .win img");
    if (heroImg) {
      list.push({
        src: heroImg.getAttribute("src"),
        title: heroImg.dataset.title || "AK Code Workspace",
        caption: heroImg.getAttribute("alt") || "",
      });
    }
    cards.forEach((card) => {
      if (card.hidden) return;
      const img = card.querySelector("img");
      const h3 = card.querySelector("h3");
      const p = card.querySelector(".card-body p");
      if (!img) return;
      list.push({
        src: img.getAttribute("src"),
        title: h3 ? h3.textContent.trim() : img.getAttribute("alt") || "",
        caption: p ? p.textContent.trim() : img.getAttribute("alt") || "",
      });
    });
    return list;
  }

  function showSlide(index) {
    if (!activeItems.length) return;
    activeIndex = (index + activeItems.length) % activeItems.length;
    const item = activeItems[activeIndex];
    lbImg.src = item.src;
    lbImg.alt = item.caption || item.title;
    lbTitle.textContent = item.title;
    lbCount.textContent = `${activeIndex + 1} / ${activeItems.length}`;
    lbCaption.textContent = item.caption;
    lbRaw.href = item.src;
  }

  function openLightbox(src) {
    activeItems = collectItems();
    const idx = activeItems.findIndex((i) => i.src === src);
    showSlide(idx >= 0 ? idx : 0);
    lb.hidden = false;
    document.body.style.overflow = "hidden";
    lbClose.focus();
  }

  function closeLightbox() {
    lb.hidden = true;
    document.body.style.overflow = "";
  }

  document.querySelectorAll("[data-zoom]").forEach((el) => {
    el.addEventListener("click", () => {
      const img = el.tagName === "IMG" ? el : el.querySelector("img");
      if (img) openLightbox(img.getAttribute("src"));
    });
  });

  lbPrev.addEventListener("click", () => showSlide(activeIndex - 1));
  lbNext.addEventListener("click", () => showSlide(activeIndex + 1));
  lbClose.addEventListener("click", closeLightbox);
  lb.addEventListener("click", (e) => {
    if (e.target === lb || e.target.classList.contains("lb-stage")) closeLightbox();
  });

  window.addEventListener("keydown", (e) => {
    if (lb.hidden) return;
    if (e.key === "Escape") closeLightbox();
    if (e.key === "ArrowLeft") showSlide(activeIndex - 1);
    if (e.key === "ArrowRight") showSlide(activeIndex + 1);
  });

  // Mobile horizontal swipe in lightbox
  let touchStartX = null;
  lb.addEventListener(
    "touchstart",
    (e) => {
      if (e.touches.length === 1) touchStartX = e.touches[0].clientX;
    },
    { passive: true },
  );
  lb.addEventListener(
    "touchend",
    (e) => {
      if (touchStartX === null || e.changedTouches.length !== 1) return;
      const dx = e.changedTouches[0].clientX - touchStartX;
      touchStartX = null;
      if (Math.abs(dx) > 48) {
        showSlide(activeIndex + (dx < 0 ? 1 : -1));
      }
    },
    { passive: true },
  );

  // Stamp release tag badge if present
  document.querySelectorAll("[data-release]").forEach((el) => {
    el.textContent = RELEASE;
  });
})();
