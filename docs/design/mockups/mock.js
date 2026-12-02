(function () {
  var params = new URLSearchParams(location.search);
  function load(key) { try { return localStorage.getItem(key); } catch (e) { return null; } }
  function save(key, value) { try { localStorage.setItem(key, value); } catch (e) {} }

  if (params.has('theme')) save('hail-mock-theme', params.get('theme'));
  if (params.has('dev')) save('hail-mock-dev', params.get('dev') === '1' ? '1' : '0');
  var theme = load('hail-mock-theme') || 'auto';
  var themeInput = document.getElementById('mock-theme-' + theme);
  if (themeInput) themeInput.checked = true;

  var dev = load('hail-mock-dev') === '1';
  var devInput = document.getElementById('mock-dev');
  if (devInput) devInput.checked = dev;

  document.addEventListener('change', function (event) {
    var target = event.target;
    if (target.name === 'mock-theme') save('hail-mock-theme', target.value);
    if (target.id === 'mock-dev') save('hail-mock-dev', target.checked ? '1' : '0');
  });

  var nodes = document.querySelectorAll('[data-state]');
  var state = params.get('state') || 'default';
  var known = Array.prototype.some.call(nodes, function (node) {
    return node.getAttribute('data-state').split(' ').indexOf(state) !== -1;
  });
  if (!known) state = 'default';
  nodes.forEach(function (node) {
    node.hidden = node.getAttribute('data-state').split(' ').indexOf(state) === -1;
  });
  document.querySelectorAll('.mock-states a').forEach(function (link) {
    var linkState = new URL(link.href).searchParams.get('state') || 'default';
    if (linkState === state) link.setAttribute('aria-current', 'true');
  });

  if (params.get('shot') === '1') document.documentElement.classList.add('mock-shot');
})();
