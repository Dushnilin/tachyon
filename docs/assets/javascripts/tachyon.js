(function () {
  function rememberLanguage() {
    var links = document.querySelectorAll(".md-select__link[hreflang]");
    links.forEach(function (link) {
      if (link.dataset.tyBound) return;
      link.dataset.tyBound = "1";
      link.addEventListener("click", function () {
        var lang = link.getAttribute("hreflang");
        if (!lang) return;
        try {
          localStorage.setItem("tachyon.language", lang);
        } catch (e) {}
      });
    });
  }

  function initEditionFilters() {
    var groups = document.querySelectorAll("[data-ty-filter-target]");
    groups.forEach(function (group) {
      if (group.dataset.tyBound) return;
      group.dataset.tyBound = "1";
      var tableId = group.getAttribute("data-ty-filter-target");
      var table = document.getElementById(tableId);
      if (!table) return;

      var buttons = group.querySelectorAll("button[data-filter]");
      buttons.forEach(function (btn) {
        btn.addEventListener("click", function () {
          var mode = btn.getAttribute("data-filter");
          buttons.forEach(function (b) {
            b.setAttribute("aria-pressed", b === btn ? "true" : "false");
          });
          var rows = table.querySelectorAll("tbody tr");
          rows.forEach(function (row) {
            var kind = row.getAttribute("data-edition") || "both";
            var show =
              mode === "all" ||
              (mode === "both" && kind === "both") ||
              (mode === "full" && kind === "full");
            row.style.display = show ? "" : "none";
          });
        });
      });
    });
  }

  function initInstallBuilders() {
    var builders = document.querySelectorAll("[data-ty-builder]");
    builders.forEach(function (root) {
      if (root.dataset.tyBound) return;
      root.dataset.tyBound = "1";

      var state = {
        platform: "openwrt",
        edition: "full",
        channel: "auto"
      };

      var cmdEl = root.querySelector("[data-ty-cmd]");
      var copyBtn = root.querySelector("[data-ty-copy]");
      var copiedText = (copyBtn && copyBtn.getAttribute("data-copied-label")) || "Copied";
      var defaultText = (copyBtn && copyBtn.textContent) || "Copy";

      function renderCmd() {
        if (!cmdEl) return;
        var args = ["-y"];
        if (state.platform === "entware") {
          args.push("--platform entware", "--root /opt");
        }
        if (state.edition === "light") {
          args.push("--light");
        }
        if (state.channel === "beta") {
          args.push("--channel beta");
        } else if (state.channel === "stable") {
          args.push("--channel stable");
        }
        cmdEl.textContent =
          'sh -c "$(curl -fsSL https://raw.githubusercontent.com/Dushnilin/tachyon/main/install.sh)" -- ' +
          args.join(" ");
      }

      root.querySelectorAll("button[data-opt][data-val]").forEach(function (btn) {
        btn.addEventListener("click", function () {
          var opt = btn.getAttribute("data-opt");
          var val = btn.getAttribute("data-val");
          state[opt] = val;
          root.querySelectorAll('button[data-opt="' + opt + '"]').forEach(function (b) {
            b.setAttribute("aria-pressed", b === btn ? "true" : "false");
          });
          renderCmd();
        });
      });

      if (copyBtn && cmdEl) {
        copyBtn.addEventListener("click", function () {
          var text = cmdEl.textContent || "";
          if (navigator.clipboard && navigator.clipboard.writeText) {
            navigator.clipboard.writeText(text).then(function () {
              copyBtn.textContent = copiedText;
              setTimeout(function () {
                copyBtn.textContent = defaultText;
              }, 1400);
            }).catch(function () {});
          }
        });
      }

      renderCmd();
    });
  }

  function bootstrap() {
    rememberLanguage();
    initEditionFilters();
    initInstallBuilders();
  }

  if (typeof document$ !== "undefined" && document$.subscribe) {
    document$.subscribe(bootstrap);
  } else {
    document.addEventListener("DOMContentLoaded", bootstrap);
  }
})();
