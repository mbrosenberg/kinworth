// Runs before the first paint, so a dark page never flashes white. It is a file
// of its own because the content security policy blocks inline scripts.
(function () {
  try {
    var stored = localStorage.getItem("kinworth-theme");
    var dark =
      stored === "dark" ||
      (stored !== "light" && window.matchMedia("(prefers-color-scheme: dark)").matches);
    if (dark) {
      document.documentElement.classList.add("dark");
    }
    document.documentElement.style.colorScheme = dark ? "dark" : "light";
  } catch (error) {}
})();
