/*!
 * Sumimi dashboard — a single, dependency-free file.
 *
 * What this is:
 *   The whole dashboard UI. It is rendered with plain DOM APIs, the charts are
 *   drawn by hand as SVG, and there is no chart library, no framework, no
 *   bundler and no build step. The file you read is the file the browser runs.
 *
 * The two views:
 *
 *   * the **overview** (总览) — every website is one panel on a single canvas.
 *     Nothing navigates: the wall is the page.
 *   * the **site view** (信息站) — the Umami-shaped detail view, opened over
 *     the wall in a centred modal. It is still one document: there is no
 *     route, no page load, no history entry for either view.
 *
 * How it is served:
 *   The Rust backend (`sumimi-service`) serves a tiny HTML shell that loads
 *   `<base>/sumimi-app.js` and `<base>/sumimi.css`. By default `<base>` is
 *   `/app` and the files are served from the `js/` directory of this repo.
 *   Setting `SUMIMI_APP_URL` points `<base>` at a CDN instead, so this file
 *   can be hosted anywhere and still drive a backend on another origin.
 *
 * Because of that, the API base URL is configurable and defaults to the origin
 * the app was served from. Override it with, in order of precedence:
 *   1. `window.SUMIMI_API_URL`
 *   2. `?api=<url>` in the page URL
 *   3. the `<meta name="sumimi-api-url">` tag in the page head
 *   4. the origin the app was served from
 *
 * Privacy:
 *   The only network requests this file makes are to the Sumimi API. There is no
 *   analytics, no tracker, no third-party asset, no web font and no CDN call.
 *
 * Note on storage:
 *   The admin token below is *the dashboard's own* credential — it lets the
 *   logged-in admin read the API. It is unrelated to the tracker (`sumimi.js`),
 *   which sets no storage at all: no cookies, no localStorage, no
 *   fingerprinting.
 */
(function () {
  'use strict';

  // --- the arithmetic --------------------------------------------------------
  //
  // **The pure part of the dashboard** ⇒ ⇒ ⇒ — the numbers it writes, the
  // buckets it cuts, the words it puts on them ⇒ ⇒ ⇒ — is handed to the
  // window here ⇒ ⇒ ⇒, so that a test can check it without a browser ⇒ ⇒ ⇒
  // (the file the browser runs is the file the test runs ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
  //
  // **And without a document there is no dashboard to draw** ⇒ ⇒ ⇒ — so the
  // file gives the arithmetic and stops there ⇒ ⇒ ⇒.
  globalThis.SUMIMI_CORE = {
    num: num,
    smartNum: smartNum,
    compactNum: compactNum,
    duration: duration,
    bytes: bytes,
    time: time,
    shortUrl: shortUrl,
    dateInput: dateInput,
    granularityFor: granularityFor,
    bucketAt: bucketAt,
    bucketText: bucketText,
    nextBucket: nextBucket,
    fillBuckets: fillBuckets,
    bucketStart: bucketStart,
    bucketSpan: bucketSpan,
    niceScale: niceScale,
    niceStep: niceStep,
    // **The telemetry's own arithmetic** ⇒ ⇒ — the reader's clock ⇒ ⇒ ⇒, the
    // tail's fold ⇒ ⇒ ⇒, and what a saved search says ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    otelTimezoneOffset: otelTimezoneOffset,
    otelStamp: otelStamp,
    otelMs: otelMs,
    otelLogKey: otelLogKey,
    otelTailFold: otelTailFold,
    otelSavedParts: otelSavedParts
  };

  if (typeof document === 'undefined') return;

  // --- the languages ---------------------------------------------------------

  /** The languages the dashboard speaks — **with the region they come from.** */
  var LANGUAGES = [
    { id: 'en', label: 'English', flag: 'GB' },
    { id: 'zh', label: '中文', flag: 'CN' },
    { id: 'ja', label: '日本語', flag: 'JP' },
    { id: 'es', label: 'Español', flag: 'ES' }
  ];

  /**
   * The strings, **in the four languages**.
   *
   * One table ⇒ ⇒ ⇒ the four read the same ⇒ ⇒ ⇒ and a word that is added
   * once appears in all four ⇒ ⇒ ⇒ (no English left behind in a Chinese
   * screen ✓ ⇒ ⇒ ⇒ and no Chinese in an English one ✓ ⇒ ⇒ ⇒).
   */
  var STRINGS = {
    'login.username': { en: 'Username', zh: '用户名', ja: 'ユーザー名', es: 'Nombre de usuario' },
    'login.password': { en: 'Password', zh: '密码', ja: 'パスワード', es: 'Contraseña' },
    'login.signin': { en: 'Sign in', zh: '登录', ja: 'ログイン', es: 'Entrar' },
    'login.slogan': { en: 'Count kitties popping into my websites.', zh: '统计跳进你网站的小猫。', ja: 'あなたのサイトに跳び込む猫の数を数えます。', es: 'Cuenta los gatos que saltan a tus sitios web.' },
    'login.needBoth': { en: 'Enter both a username and a password.', zh: '用户名与密码都要填。', ja: 'ユーザー名とパスワードの両方を入力してください。', es: 'Escribe un usuario y una contraseña.' },
    'login.signingIn': { en: 'Signing in…', zh: '正在登录…', ja: 'サインイン中…', es: 'Iniciando sesión…' },
    'login.expired': { en: 'Your session expired. Please sign in again.', zh: '登录已过期，请重新登录。', ja: 'セッションの有効期限が切れました。もう一度サインインしてください。', es: 'Tu sesión ha caducado. Vuelve a iniciar sesión.' },
    'shell.previousWindow': { en: 'The window before', zh: '上一个窗口', ja: '前の期間', es: 'El período anterior' },
    'shell.nextWindow': { en: 'The window after', zh: '下一个窗口', ja: '次の期間', es: 'El período siguiente' },
    'shell.range': { en: 'Time range', zh: '时间范围', ja: '期間', es: 'Rango de tiempo' },
    'shell.custom': { en: 'Custom', zh: '自定义', ja: 'カスタム', es: 'Personalizado' },
    'shell.from': { en: 'From', zh: '从', ja: '開始', es: 'Desde' },
    'shell.to': { en: 'To', zh: '到', ja: '終了', es: 'Hasta' },
    'shell.lastDay': { en: 'The last day is included.', zh: '含最后一天。', ja: '最後の日も含まれます。', es: 'El último día está incluido.' },
    'shell.refresh': { en: 'Refresh the overview', zh: '刷新总览', ja: '概要を更新', es: 'Actualizar el resumen' },
    'shell.auto': { en: 'Refresh the wall every 30 seconds', zh: '每 30 秒自动刷新', ja: '30 秒ごとに自動で更新', es: 'Actualizar el panel cada 30 segundos' },
    'shell.theme': { en: 'The theme', zh: '主题', ja: 'テーマ', es: 'El tema' },
    'shell.marked': { en: 'Marked', zh: '已标记', ja: 'マーク済み', es: 'Marcado' },
    'shell.markedHint': { en: 'Count these kinds of visits anyway.', zh: '这些种类的访问照样计入。', ja: 'この種類の訪問も数えます。', es: 'Cuenta estas visitas de todos modos.' },
    'shell.live': { en: 'Live', zh: '实时', ja: 'ライブ', es: 'En vivo' },
    'shell.stale': { en: 'Stale', zh: '已过期', ja: '古い', es: 'Obsoleto' },
    'shell.slowest': { en: 'Slowest ', zh: '最慢 ', ja: '最慢 ', es: 'Más lento ' },
    'shell.updated': { en: 'Updated ', zh: '更新于 ', ja: '更新 ', es: 'Actualizado ' },
    'shell.screensPerRow': { en: 'Screens per row', zh: '每行几块', ja: '1 行あたりの画面数', es: 'Paneles por fila' },
    'shell.websites': { en: 'Websites', zh: '网站', ja: 'サイト', es: 'Sitios web' },
    'shell.wall': { en: 'Site overview', zh: '站点总览', ja: 'サイト一覧', es: 'Resumen de sitios' },
    'shell.health': { en: 'Health management', zh: '健康管理', ja: 'ヘルス管理', es: 'Gestión de salud' },    'uptime.title': { en: 'Uptime', zh: '可用性', ja: '稼働状況', es: 'Disponibilidad' },
    'otel.title': { en: 'Telemetry', zh: '遥测', ja: 'テレメトリ', es: 'Telemetría' },
    'otel.subtitle': { en: 'What the OpenTelemetry data says — the resources, the logs, the metrics', zh: 'OpenTelemetry 的数据 —— 资源、日志、指标', ja: 'OpenTelemetry のデータ —— リソース、ログ、メトリクス', es: 'Lo que dicen los datos de OpenTelemetry — los recursos, los registros, las métricas' },
    'otel.resources': { en: 'The resources', zh: '资源', ja: 'リソース', es: 'Los recursos' },
    'otel.logs': { en: 'The logs', zh: '日志', ja: 'ログ', es: 'Los registros' },
    'otel.metrics': { en: 'The metrics', zh: '指标', ja: 'メトリクス', es: 'Las métricas' },
    'otel.empty': { en: 'Nothing yet', zh: '还没有', ja: 'まだない', es: 'Nada todavía' },
    'otel.services': { en: 'The services', zh: '服务', ja: 'サービス', es: 'Los servicios' },
    'otel.serviceCount': { en: '{n} services', zh: '{n} 个服务', ja: '{n} サービス', es: '{n} servicios' },
    'otel.viewAll': { en: 'Everything', zh: '全局', ja: '全体', es: 'Todo' },
    'otel.followTrace': { en: 'Follow this trace', zh: '追踪这条 trace', ja: 'このトレースを追う', es: 'Seguir este trace' },
    'otel.expand': { en: 'Open', zh: '展开', ja: '開く', es: 'Abrir' },
    'otel.collapse': { en: 'Close', zh: '收起', ja: '閉じる', es: 'Cerrar' },
    'otel.traceRecords': { en: '{n} records', zh: '{n} 条记录', ja: '{n} 件', es: '{n} registros' },
    'otel.traceSpans': { en: '{n} spans', zh: '{n} 个 span', ja: '{n} span', es: '{n} spans' },
    'otel.fallService': { en: 'the service and the operation', zh: '服务与操作', ja: 'サービスとオペレーション', es: 'el servicio y la operación' },
    'otel.fallTime': { en: 'the time of the trace', zh: '这条 trace 的时间', ja: 'トレースの時間', es: 'el tiempo del trace' },
    'otel.fallDuration': { en: 'the duration', zh: '耗时', ja: '所要時間', es: 'la duración' },
    'otel.traceServices': { en: '{n} services', zh: '{n} 个服务', ja: '{n} サービス', es: '{n} servicios' },
    'otel.traceOutcome': { en: 'worst {sev}', zh: '最坏 {sev}', ja: '最大 {sev}', es: 'peor {sev}' },
    'otel.leaveTrace': { en: 'Leave the trace', zh: '离开这条 trace', ja: 'トレースを離れる', es: 'Salir del trace' },
    'otel.servicePods': { en: '{n} instances', zh: '{n} 个实例', ja: '{n} インスタンス', es: '{n} instancias' },
    'otel.tabLogs': { en: 'Logs', zh: '日志', ja: 'ログ', es: 'Registros' },
    'otel.tabMetrics': { en: 'Metrics', zh: '指标', ja: 'メトリクス', es: 'Métricas' },
    'otel.tileResources': { en: 'services', zh: '服务', ja: 'サービス', es: 'servicios' },
    'otel.tileLogsPerMinute': { en: 'logs a minute', zh: '每分钟日志', ja: '1分あたりのログ', es: 'registros por minuto' },
    'otel.tileErrorsPerMinute': { en: 'errors a minute', zh: '每分钟错误', ja: '1分あたりのエラー', es: 'errores por minuto' },
    'otel.tileErrorRate': { en: 'the error rate', zh: '错误率', ja: 'エラー率', es: 'la tasa de errores' },
    'otel.filterSeverity': { en: 'severity', zh: '级别', ja: '重大度', es: 'severidad' },
    'otel.filterService': { en: 'the service', zh: '服务', ja: 'サービス', es: 'el servicio' },
    'otel.filterAll': { en: 'all the services', zh: '全部服务', ja: 'すべてのサービス', es: 'todos los servicios' },
    'otel.searchPlaceholder': { en: 'search the bodies', zh: '搜索正文', ja: '本文を検索', es: 'buscar en los cuerpos' },
    'otel.fullTextPlaceholder': { en: 'full text: the words of the archive', zh: '全文：搜索归档里的字句', ja: '全文：アーカイブの語を検索', es: 'texto completo: las palabras del archivo' },
    'otel.fullTextTitle': { en: 'the full-text hits', zh: '全文命中的行', ja: '全文検索のヒット', es: 'los aciertos del texto completo' },
    'otel.fullTextEmpty': { en: 'nothing holds those words', zh: '没有行写着这些字', ja: 'その語を持つ行はありません', es: 'ninguna fila tiene esas palabras' },
    'otel.fullTextBuiltAt': { en: 'the index was built at', zh: '索引建于', ja: '索引の作成時刻', es: 'el índice se creó el' },
    'otel.filterPlaceholder': { en: 'the conditions: http.status_code >= 500', zh: '条件：http.status_code >= 500', ja: '条件: http.status_code >= 500', es: 'las condiciones: http.status_code >= 500' },
    'otel.facet': { en: 'the values of', zh: '取值', ja: '値', es: 'los valores de' },
    'otel.hiddenRows': { en: '{n} rows said the same thing again', zh: '{n} 行重复了同一句话', ja: '{n} 行が同じことを言いました', es: '{n} filas dijeron lo mismo' },
    'otel.savedName': { en: 'the name of it', zh: '起个名字', ja: '名前', es: 'su nombre' },
    'otel.saveSearch': { en: 'save', zh: '存下', ja: '保存', es: 'guardar' },
    'otel.favorite': { en: 'one of the favourites', zh: '收藏', ja: 'お気に入り', es: 'favorito' },
    'otel.forget': { en: 'forget it', zh: '忘掉', ja: '削除', es: 'olvidarlo' },
    'otel.groupBy': { en: 'group by', zh: '按属性分组', ja: '属性で分ける', es: 'agrupar por' },
    'otel.groupByNone': { en: 'the whole series', zh: '不分', ja: '分けない', es: 'sin agrupar' },
    'otel.tail': { en: 'tail', zh: '跟随', ja: '追従', es: 'cola' },
    'otel.tailHint': { en: 'keep the newest rows coming', zh: '让最新的行不断进来', ja: '最新の行を流し込む', es: 'que lleguen las filas nuevas' },
    'otel.zone': { en: 'the zone', zh: '时区', ja: 'タイムゾーン', es: 'la zona' },
    'otel.zoneLocal': { en: 'local', zh: '本地', ja: 'ローカル', es: 'local' },
    'otel.exemplar': { en: 'the trace it stands for:', zh: '它代表的那条 trace：', ja: '対応するトレース：', es: 'el trazo que representa:' },
    'otel.palette': { en: 'the commands', zh: '命令', ja: 'コマンド', es: 'los comandos' },
    'otel.columns': { en: 'columns', zh: '列', ja: '列', es: 'columnas' },
    'otel.columnsHint': { en: 'choose what the list shows', zh: '选择列表显示的列', ja: '表示する列を選ぶ', es: 'elige las columnas' },
    'otel.denoise': { en: 'denoise', zh: '去重', ja: '重複を除く', es: 'sin ruido' },
    'otel.denoiseHint': { en: 'hide the rows that say the same thing again', zh: '隐藏重复的行', ja: '同じ行を隠す', es: 'oculta las filas repetidas' },
    'otel.facetSearch': { en: 'the attributes', zh: '属性名', ja: '属性名', es: 'los atributos' },
    'otel.facetEmpty': { en: 'Nothing to group by here', zh: '这里没有可分组的值', ja: 'ここでグループできる値がありません', es: 'Nada que agrupar aquí' },
    'otel.facetUse': { en: 'Filter by this value', zh: '按这个值筛选', ja: 'この値でフィルタ', es: 'Filtrar por este valor' },
    'otel.compare': { en: 'the change', zh: '变化', ja: '変化', es: 'el cambio' },
    'otel.tabTraces': { en: 'Traces', zh: '链路', ja: 'トレース', es: 'Trazas' },
    'otel.traces': { en: 'The traces', zh: '链路', ja: 'トレース', es: 'Las trazas' },
    'otel.tracesEmpty': { en: 'No chains in this window', zh: '这个窗口里没有链路', ja: 'このウィンドウにトレースはありません', es: 'No hay trazas en esta ventana' },
    'otel.clearFilters': { en: 'clear the filters', zh: '清除筛选', ja: 'フィルタを解除', es: 'quitar los filtros' },
    'otel.showing': { en: 'The newest {shown} of {total}', zh: '最新的 {shown} 条，共 {total} 条', ja: '最新 {shown} 件（全 {total} 件）', es: 'Los {shown} más recientes de {total}' },
    'otel.showingFiltered': { en: 'The newest {shown} of {total} in the window — the filters narrow the list', zh: '窗口内最新的 {shown} 条，共 {total} 条 —— 筛选条件缩小了列表', ja: 'ウィンドウ内の最新 {shown} 件（全 {total} 件）— フィルタで一覧は狭まる', es: 'Los {shown} más recientes de {total} en la ventana — los filtros acortan la lista' },
    'otel.loadMore': { en: 'Load more', zh: '加载更多', ja: 'もっと読み込む', es: 'Cargar más' },
    'otel.noLogs': { en: 'No log records in this window', zh: '这个窗口里没有日志记录', ja: 'このウィンドウにログレコードはありません', es: 'No hay registros en esta ventana' },
    'otel.noLogsHint': { en: 'The telemetry may be sending something else, or the window may be empty.', zh: '遥测可能发的是别的东西，或者这个窗口是空的。', ja: 'テレメトリが別のものを送っているか、ウィンドウが空です。', es: 'La telemetría puede estar enviando otra cosa, o la ventana está vacía.' },
    'otel.noMetrics': { en: 'No metrics in this window', zh: '这个窗口里没有指标', ja: 'このウィンドウにメトリクスはありません', es: 'No hay métricas en esta ventana' },
    'otel.noMetricsHint': { en: 'The instance keeps what the collector sends; there is none of it here.', zh: '实例保存采集器发来的东西；这里没有。', ja: 'インスタンスはコレクタが送ったものを保管します。ここにはありません。', es: 'La instancia guarda lo que envía el colector; aquí no hay nada.' },
    'otel.noServices': { en: 'No resources in this window', zh: '这个窗口里没有资源', ja: 'このウィンドウにリソースはありません', es: 'No hay recursos en esta ventana' },
    'otel.noTelemetryHint': { en: 'Point an OpenTelemetry collector at this instance and the resources, the logs and the metrics will appear here.', zh: '把一个 OpenTelemetry 采集器指向这个实例，资源、日志和指标就会出现在这里。', ja: 'OpenTelemetry コレクタをこのインスタンスに向ければ、リソース・ログ・メトリクスがここに出ます。', es: 'Apunta un colector de OpenTelemetry a esta instancia y los recursos, los registros y las métricas aparecerán aquí.' },
    'otel.emptyWindow': { en: 'Nothing in this window', zh: '这个窗口里什么都没有', ja: 'このウィンドウには何もない', es: 'Nada en esta ventana' },
    'otel.logCount': { en: 'logs', zh: '条日志', ja: '件のログ', es: 'registros' },
    'otel.errorCount': { en: 'errors', zh: '个错误', ja: '件のエラー', es: 'errores' },
    'otel.record': { en: 'the record', zh: '这一行', ja: 'この行', es: 'la fila' },
    'otel.close': { en: 'Close', zh: '关闭', ja: '閉じる', es: 'Cerrar' },
    'otel.overview': { en: 'Overview', zh: '概览', ja: '概要', es: 'Resumen' },
    'otel.parsed': { en: 'Parsed', zh: '逐字段', ja: 'フィールド', es: 'Campos' },
    'otel.infrastructure': { en: 'Infrastructure', zh: '基础设施', ja: 'インフラ', es: 'Infraestructura' },
    'otel.raw': { en: 'the raw row', zh: '原始数据', ja: '生データ', es: 'la fila cruda' },
    'otel.noAttributes': { en: 'it carries no attributes', zh: '它没有属性', ja: '属性はありません', es: 'no lleva atributos' },
    'otel.eventName': { en: 'event_name', zh: '事件名', ja: 'イベント名', es: 'event_name' },
    'otel.parent': { en: 'parent_span_id', zh: '父 span', ja: '親 span', es: 'parent_span_id' },
    'otel.kind': { en: 'kind', zh: '类型', ja: '種別', es: 'tipo' },
    'otel.duration': { en: 'duration', zh: '耗时', ja: '所要時間', es: 'duración' },
    'otel.status': { en: 'status', zh: '状态', ja: '状態', es: 'estado' },
    'otel.severity': { en: 'severity', zh: '严重级别', ja: '重大度', es: 'severidad' },
    'otel.time': { en: 'time', zh: '时间', ja: '時刻', es: 'hora' },
    'otel.trace': { en: 'trace_id', zh: 'trace id', ja: 'trace id', es: 'trace_id' },
    'otel.span': { en: 'span_id', zh: 'span id', ja: 'span id', es: 'span_id' },
    'otel.scope': { en: 'scope', zh: 'scope', ja: 'scope', es: 'scope' },
    'otel.observed': { en: 'observed', zh: '观测时刻', ja: '観測時刻', es: 'observado' },
    'otel.service': { en: 'service', zh: '服务', ja: 'サービス', es: 'servicio' },
    'otel.stripLabel': { en: 'The volume of the window: {n} logs, {m} errors', zh: '窗口的量：{n} 条日志，{m} 个错误', ja: 'ウィンドウの量：{n} 件のログ、{m} 件のエラー', es: 'El volumen de la ventana: {n} registros, {m} errores' },
    'otel.sev.fatal': { en: 'FATAL', zh: 'FATAL', ja: 'FATAL', es: 'FATAL' },
    'otel.sev.error': { en: 'ERROR', zh: 'ERROR', ja: 'ERROR', es: 'ERROR' },
    'otel.sev.warn': { en: 'WARN', zh: 'WARN', ja: 'WARN', es: 'WARN' },
    'otel.sev.info': { en: 'INFO', zh: 'INFO', ja: 'INFO', es: 'INFO' },
    'otel.sev.debug': { en: 'DEBUG', zh: 'DEBUG', ja: 'DEBUG', es: 'DEBUG' },
    'otel.sev.trace': { en: 'TRACE', zh: 'TRACE', ja: 'TRACE', es: 'TRACE' },
    'otel.sev.none': { en: '—', zh: '—', ja: '—', es: '—' },
    'otel.trace': { en: 'the trace', zh: '追踪', ja: 'トレース', es: 'la traza' },
    'otel.span': { en: 'the span', zh: '跨度', ja: 'スパン', es: 'el span' },
    'otel.observed': { en: 'observed at', zh: '观测于', ja: '観測時刻', es: 'observado' },
    'otel.attributes': { en: 'the attributes', zh: '属性', ja: '属性', es: 'los atributos' },
    'otel.serviceSelected': { en: 'this service is chosen — click it again to let it go', zh: '已选中这个服务 —— 再点一次取消', ja: 'このサービスが選ばれています — もう一度押すと解除します', es: 'Este servicio está elegido — púlsalo otra vez para soltarlo' },
    'otel.metricPoints': { en: '{n} points', zh: '{n} 个点', ja: '{n} 点', es: '{n} puntos' },
    'otel.metricEmpty': { en: 'Pick a metric and its series is drawn here.', zh: '选一个指标，它的曲线就画在这里。', ja: 'メトリクスを選ぶと系列がここに描かれます。', es: 'Elige una métrica y su serie se dibuja aquí.' },
    'uptime.subtitle': { en: 'The servers you watch, and whether they answer', zh: '你看着的那些机器，它们答不答话', ja: '見守っているサーバーと、その応答', es: 'Los servidores que vigilas y si responden' },
    'uptime.addName': { en: 'Name', zh: '名字', ja: '名前', es: 'Nombre' },
    'uptime.addUrl': { en: 'Address', zh: '地址', ja: 'アドレス', es: 'Dirección' },
    'uptime.add': { en: 'Watch it', zh: '开始监控', ja: '監視する', es: 'Vigilarlo' },
    'uptime.everyMinute': { en: 'It is asked once a minute.', zh: '每分钟问一次。', ja: '1分に1回確認します。', es: 'Se pregunta una vez por minuto.' },
    'uptime.empty': { en: 'Nothing is watched yet', zh: '还没有监控任何地址', ja: 'まだ何も監視していません', es: 'Todavía no se vigila nada' },
    'uptime.emptyHint': { en: 'Add the address of a server above, and the panel will ask it every minute.', zh: '在上面加一个机器的地址，面板每分钟问它一次。', ja: '上にサーバーのアドレスを追加すると、1分ごとに確認します。', es: 'Añade arriba la dirección de un servidor y el panel lo preguntará cada minuto.' },
    'uptime.state': { en: 'Right now', zh: '现在', ja: 'いま', es: 'Ahora' },
    'uptime.up': { en: 'up', zh: '正常', ja: '稼働中', es: 'activo' },
    'uptime.down': { en: 'down', zh: '倒了', ja: '停止', es: 'caído' },
    'uptime.unknown': { en: 'cannot tell', zh: '说不清', ja: '判断不能', es: 'indeterminado' },
    'uptime.none': { en: 'not checked yet', zh: '还没有检查过', ja: 'まだ未チェック', es: 'sin comprobar' },
    'uptime.availability': { en: 'available', zh: '可用率', ja: '稼働率', es: 'disponible' },
    'uptime.checks': { en: 'checks', zh: '次检查', ja: '回のチェック', es: 'comprobaciones' },
    'uptime.check': { en: 'check', zh: '次检查', ja: '回のチェック', es: 'comprobación' },
    'uptime.days': { en: 'days', zh: '天', ja: '日', es: 'días' },
    'uptime.hours': { en: 'hours', zh: '小时', ja: '時間', es: 'horas' },
    'uptime.minutes': { en: 'minutes', zh: '分钟', ja: '分', es: 'minutos' },
    'uptime.average': { en: 'average', zh: '平均', ja: '平均', es: 'media' },
    'uptime.offline': { en: 'we could not say', zh: '次我们答不出来', ja: '回回答できなかった', es: 'no pudimos decirlo' },
    'uptime.checkNow': { en: 'Check now', zh: '现在检查一次', ja: '今すぐ確認', es: 'Comprobar ahora' },
    'uptime.pause': { en: 'Pause', zh: '暂停', ja: '一時停止', es: 'Pausar' },
    'uptime.resume': { en: 'Resume', zh: '恢复', ja: '再開', es: 'Reanudar' },
    'uptime.paused': { en: 'paused', zh: '已暂停', ja: '一時停止中', es: 'en pausa' },
    'uptime.maintenance': { en: 'maintenance', zh: '维护中', ja: 'メンテナンス中', es: 'mantenimiento' },
    'uptime.maintenanceOne': { en: 'Maintain 1h', zh: '维护一小时', ja: '1時間メンテナンス', es: 'Mantenimiento 1h' },
    'uptime.maintenanceClear': { en: 'End maintenance', zh: '结束维护', ja: 'メンテナンス終了', es: 'Fin del mantenimiento' },
    'uptime.events': { en: 'events', zh: '次事件', ja: '件の障害', es: 'incidencias' },
    'uptime.eventLast': { en: 'the last one', zh: '最近一次', ja: '直近', es: 'la última' },
    'uptime.eventGoing': { en: 'an event is going on', zh: '有一次事件正在进行', ja: '障害発生中', es: 'hay una incidencia en curso' },
    'uptime.justNow': { en: 'just now', zh: '刚刚', ja: 'たった今', es: 'ahora mismo' },
    'uptime.hoursAgo': { en: 'hours ago', zh: '小时前', ja: '時間前', es: 'horas atrás' },
    'uptime.daysAgo': { en: 'days ago', zh: '天前', ja: '日前', es: 'días atrás' },
    'uptime.probes': { en: 'What is watched', zh: '看着哪些地址', ja: '監視対象', es: 'Qué se vigila' },
    'uptime.addProbe': { en: 'Add an address', zh: '加一个地址', ja: 'アドレスを追加', es: 'Añadir una dirección' },
    'uptime.removeProbe': { en: 'Stop watching', zh: '不看了', ja: '監視を止める', es: 'Dejar de vigilar' },
    'uptime.noProbes': { en: 'Only the website itself', zh: '只有这个站自己', ja: 'サイト自身のみ', es: 'Solo el sitio' },
    'uptime.monitors': { en: 'watched', zh: '被看着的', ja: '監視中', es: 'vigilados' },
    'uptime.filter.all': { en: 'all', zh: '全部', ja: 'すべて', es: 'todos' },
    'uptime.filter.tag': { en: 'tag', zh: '标签', ja: 'タグ', es: 'etiqueta' },
    'uptime.type': { en: 'kind', zh: '类型', ja: '種類', es: 'tipo' },
    'uptime.fold': { en: 'Fold it away', zh: '折起来', ja: '折りたたむ', es: 'Plegarlo' },
    'uptime.unfold': { en: 'Open it', zh: '展开', ja: '開く', es: 'Abrirlo' },
    'uptime.group': { en: 'Group', zh: '组', ja: 'グループ', es: 'Grupo' },
    'uptime.viewAll': { en: 'All', zh: '全部', ja: 'すべて', es: 'Todo' },
    'uptime.views': { en: 'Views', zh: '视图', ja: 'ビュー', es: 'Vistas' },
    'uptime.ungrouped': { en: 'Ungrouped', zh: '未分组', ja: '未分類', es: 'Sin grupo' },
    'uptime.name': { en: 'Name', zh: '名字', ja: '名前', es: 'Nombre' },
    'uptime.noEvents': { en: 'Nothing has changed.', zh: '还没有什么变化。', ja: 'まだ変化はありません。', es: 'Todavía no ha cambiado nada.' },
    'uptime.cancel': { en: 'Cancel', zh: '算了', ja: 'やめる', es: 'Cancelar' },
    'uptime.showMore': { en: 'Show more', zh: '再多些', ja: 'もっと見る', es: 'Ver más' },
    'uptime.eventsTitle': { en: 'Events', zh: '事件', ja: 'イベント', es: 'Incidencias' },
    'uptime.groupWatched': { en: 'What is watched', zh: '看着什么', ja: '何を見ているか', es: 'Qué se vigila' },
    'uptime.groupAnswer': { en: 'What counts as up', zh: '什么算答上了', ja: '何を正常とみなすか', es: 'Qué cuenta como activo' },
    'uptime.groupRequest': { en: 'The request', zh: '这个请求', ja: 'このリクエスト', es: 'La petición' },
    'uptime.groupResolver': { en: 'The resolver', zh: '解析', ja: '名前解決', es: 'La resolución' },
    'uptime.groupHome': { en: 'Where it lives', zh: '它住在哪', ja: 'どこにいるか', es: 'Dónde vive' },
    'uptime.search': { en: 'Search', zh: '搜索', ja: '検索', es: 'Buscar' },
    'uptime.fieldDescription': { en: 'Description', zh: '描述', ja: '説明', es: 'Descripción' },
    'uptime.fieldWeight': { en: 'Order', zh: '排序', ja: '並び順', es: 'Orden' },
    'uptime.fieldMethod': { en: 'Method', zh: '方法', ja: 'メソッド', es: 'Método' },
    'uptime.fieldBody': { en: 'Body', zh: '请求体', ja: 'リクエストボディ', es: 'Cuerpo' },
    'uptime.fieldHeaders': { en: 'Headers', zh: '请求头', ja: 'ヘッダ', es: 'Cabeceras' },
    'uptime.fieldMaxRedirects': { en: 'Redirects', zh: '最多跳几次', ja: 'リダイレクトの上限', es: 'Redirecciones' },
    'uptime.fieldIgnoreTls': { en: 'Ignore the certificate', zh: '不管证书', ja: '証明書を無視', es: 'Ignorar el certificado' },
    'uptime.fieldDnsType': { en: 'The record', zh: '记录类型', ja: 'レコード種別', es: 'El registro' },
    'uptime.fieldDnsServer': { en: 'The resolver', zh: '解析服务器', ja: 'リゾルバ', es: 'El resolutor' },
    'uptime.maintenanceTitle': { en: 'Maintenance windows', zh: '维护窗口', ja: 'メンテナンス期間', es: 'Ventanas de mantenimiento' },
    'uptime.maintenanceSubtitle': { en: 'When the monitors are not judged.', zh: '什么时候不判那些被看着的东西。', ja: '監視を判定しないとき。', es: 'Cuándo no se juzga a los monitores.' },
    'uptime.noWindows': { en: 'No windows yet.', zh: '还没有维护窗口。', ja: 'まだメンテナンス期間はありません。', es: 'Todavía no hay ventanas.' },
    'uptime.noWindowsHint': { en: 'Make one above — it can cover several monitors.', zh: '在上面新建一个 —— 它可以罩住好几个。', ja: '上で作れます —— 複数の monitor を覆えます。', es: 'Crea una arriba — puede cubrir varios monitores.' },
    'uptime.addWindow': { en: 'Make the window', zh: '建这个窗口', ja: '期間を作る', es: 'Crear la ventana' },
    'uptime.windowOff': { en: 'off', zh: '关了', ja: '停止中', es: 'apagada' },
    'uptime.windowPause': { en: 'Switch it off', zh: '关掉它', ja: '止める', es: 'Apagarla' },
    'uptime.windowResume': { en: 'Switch it on', zh: '打开它', ja: '有効にする', es: 'Encenderla' },
    'uptime.targetsCovered': { en: 'monitors covered', zh: '个被罩住的', ja: '件の monitor', es: 'monitores cubiertos' },
    'uptime.fieldTitle': { en: 'Name', zh: '名字', ja: '名前', es: 'Nombre' },
    'uptime.fieldStrategy': { en: 'Strategy', zh: '策略', ja: '方式', es: 'Estrategia' },
    'uptime.fieldStartDate': { en: 'Starts on', zh: '从哪天开始', ja: '開始日', es: 'Empieza el' },
    'uptime.fieldEndDate': { en: 'Ends on', zh: '到哪天结束', ja: '終了日', es: 'Termina el' },
    'uptime.fieldStartTime': { en: 'From', zh: '几点开始', ja: '開始時刻', es: 'Desde' },
    'uptime.fieldEndTime': { en: 'To', zh: '几点结束', ja: '終了時刻', es: 'Hasta' },
    'uptime.fieldInterval': { en: 'Every (days)', zh: '每隔（天）', ja: '間隔（日）', es: 'Cada (días)' },
    'uptime.fieldCron': { en: 'Cron', zh: 'Cron 表达式', ja: 'Cron', es: 'Cron' },
    'uptime.fieldDuration': { en: 'Each turn lasts (minutes)', zh: '每次持续（分钟）', ja: '1回の上限（分）', es: 'Cada turno dura (minutos)' },
    'uptime.fieldWeekdays': { en: 'The weekdays', zh: '星期几', ja: '曜日', es: 'Los días' },
    'uptime.fieldDaysOfMonth': { en: 'The days of the month', zh: '几号', ja: '日付', es: 'Los días del mes' },
    'uptime.fieldTargets': { en: 'The monitors it covers', zh: '它罩住哪些', ja: '対象の monitor', es: 'Los monitores que cubre' },
    'uptime.fieldWindowManual': { en: 'It is open while it is on', zh: '开着的时候就是开的', ja: '有効なら常に開いています', es: 'Está abierta mientras esté encendida' },
    'uptime.manualHint': { en: 'You switch it on and off yourself.', zh: '你自己开开关。', ja: '自分で有効・無効にします。', es: 'La enciendes y apagas tú.' },
    'uptime.statNow': { en: 'Response', zh: '这次的响应', ja: '応答', es: 'Respuesta' },
    'uptime.statAverage': { en: 'Average (24h)', zh: '24 小时平均', ja: '24時間の平均', es: 'Media (24h)' },
    'uptime.stat24h': { en: 'Uptime (24h)', zh: '24 小时可用率', ja: '稼働率 (24時間)', es: 'Disponibilidad (24h)' },
    'uptime.stat30d': { en: 'Uptime (30d)', zh: '30 天可用率', ja: '稼働率 (30日)', es: 'Disponibilidad (30d)' },
    'uptime.chartLabel': { en: 'The response times', zh: '响应时间', ja: '応答時間', es: 'Los tiempos de respuesta' },
    'uptime.settings': { en: 'Settings', zh: '设置', ja: '設定', es: 'Ajustes' },
    'uptime.save': { en: 'Save', zh: '保存', ja: '保存', es: 'Guardar' },
    'uptime.back': { en: 'Back to the list', zh: '回到列表', ja: '一覧へ戻る', es: 'Volver a la lista' },
    'uptime.recentChecks': { en: 'The recent heartbeats', zh: '最近的心跳', ja: '最近のハートビート', es: 'Los latidos recientes' },
    'uptime.when': { en: 'When', zh: '时刻', ja: '時刻', es: 'Cuándo' },
    'uptime.state': { en: 'State', zh: '状态', ja: '状態', es: 'Estado' },
    'uptime.message': { en: 'What happened', zh: '出了什么事', ja: '何が起きたか', es: 'Qué pasó' },
    'uptime.noChecks': { en: 'Nothing has been checked yet.', zh: '还没有检查过。', ja: 'まだチェックされていません。', es: 'Todavía no se ha comprobado nada.' },
    'uptime.fieldName': { en: 'Name', zh: '名字', ja: '名前', es: 'Nombre' },
    'uptime.fieldKind': { en: 'Kind', zh: '类型', ja: '種類', es: 'Tipo' },
    'uptime.fieldUrl': { en: 'Address', zh: '地址', ja: 'アドレス', es: 'Dirección' },
    'uptime.fieldInterval': { en: 'Every (seconds)', zh: '每隔（秒）', ja: '間隔（秒）', es: 'Cada (segundos)' },
    'uptime.fieldTimeout': { en: 'Timeout (seconds)', zh: '超时（秒）', ja: 'タイムアウト（秒）', es: 'Tiempo de espera (segundos)' },
    'uptime.fieldRetries': { en: 'Retries', zh: '重试次数', ja: '再試行回数', es: 'Reintentos' },
    'uptime.fieldRetryInterval': { en: 'Between tries (seconds)', zh: '两次之间（秒）', ja: '試行の間隔（秒）', es: 'Entre intentos (segundos)' },
    'uptime.fieldCodes': { en: 'Codes that are up', zh: '算 up 的码', ja: 'up にするコード', es: 'Códigos que son up' },
    'uptime.fieldKeyword': { en: 'The word the body must carry', zh: '正文必须带的词', ja: '本文が含むべき語', es: 'La palabra que debe traer el cuerpo' },
    'uptime.fieldInvert': { en: 'The word must NOT be there', zh: '正文不能有这个词', ja: '本文にこの語があってはならない', es: 'La palabra NO debe estar' },
    'uptime.fieldUpside': { en: 'A down answer is up', zh: 'down 算 up', ja: 'down を up にする', es: 'Una respuesta down es up' },
    'uptime.fieldJsonPath': { en: 'The path in the body', zh: '正文里的路径', ja: '本文内のパス', es: 'La ruta en el cuerpo' },
    'uptime.fieldJsonOperator': { en: 'How it is compared', zh: '怎么比', ja: '比較方法', es: 'Cómo se compara' },
    'uptime.fieldExpected': { en: 'What it must be', zh: '必须是什么', ja: '期待する値', es: 'Lo que debe ser' },
    'uptime.fieldTags': { en: 'Tags (comma separated)', zh: '标签（逗号分开）', ja: 'タグ（カンマ区切り）', es: 'Etiquetas (separadas por comas)' },
    'uptime.fieldGroup': { en: 'The group it is in', zh: '它在哪个组里', ja: '所属グループ', es: 'El grupo en el que está' },
    'uptime.fieldPaused': { en: 'Paused — it is not asked', zh: '暂停 —— 不再问它', ja: '一時停止（問い合わせない）', es: 'En pausa — no se pregunta' },
    'uptime.intoGroup': { en: 'Go into it', zh: '进到它里面', ja: '中に入る', es: 'Entrar en él' },
    'uptime.inGroup': { en: 'Put it under', zh: '放进', ja: '入れる', es: 'Ponerlo en' },
    'uptime.noGroup': { en: 'Not in a group', zh: '不放在任何组里', ja: 'どのグループにも入らない', es: 'Fuera de todo grupo' },
    'uptime.workspaces': { en: 'workspaces', zh: '工作区', ja: 'ワークスペース', es: 'espacios de trabajo' },
    'uptime.statusPage': { en: 'Status page', zh: '状态页', ja: 'ステータスページ', es: 'Página de estado' },
    'uptime.statusPageHint': { en: 'The page the outside sees', zh: '对外的那一页', ja: '外から見えるページ', es: 'La página que ve el exterior' },
    'uptime.remove': { en: 'Delete', zh: '删除', ja: '削除', es: 'Eliminar' },
    'uptime.removeAsk': { en: 'Delete it? It will not be watched any more. Its history stays on the disk, but the page will not show it.', zh: '删除吗？它不再被看着。历史还在盘上，但页面不再显示它。', ja: '削除しますか？監視されなくなります。履歴は disk に残りますが、ページには出ません。', es: '¿Eliminarlo? Dejará de vigilarse. Su historial sigue en el disco, pero la página ya no lo mostrará.' },
    'uptime.removeYes': { en: 'Delete it', zh: '删除', ja: '削除する', es: 'Eliminarlo' },
    'uptime.removeNo': { en: 'Keep it', zh: '留着', ja: '残す', es: 'Conservarlo' },
    'uptime.every': { en: 'every', zh: '每', ja: '毎', es: 'cada' },
    'uptime.seconds': { en: 'seconds', zh: '秒', ja: '秒', es: 'segundos' },
    'uptime.instanceInterval': { en: 'the instance\u2019s interval', zh: '跟实例一样', ja: 'インスタンスと同じ', es: 'el intervalo de la instancia' },
    'uptime.advanced': { en: 'the rules', zh: '规则', ja: 'ルール', es: 'las reglas' },
    'uptime.acceptedCodes': { en: 'the codes that are up (200-299)', zh: '什么算正常（200-299）', ja: '正常なコード (200-299)', es: 'los codigos que son correctos (200-299)' },
    'uptime.keyword': { en: 'a word the body must carry', zh: '正文里必须有这个词', ja: '本文に必須の語', es: 'una palabra que el cuerpo debe traer' },
    'uptime.invertKeyword': { en: 'and it must NOT be there', zh: '而且不能有这个词', ja: 'かつ 없어야ならない', es: 'y no debe estar' },
    'uptime.upsideDown': { en: 'a down answer means up', zh: '反过来：不通算通', ja: '逆の判定（不通なら通）', es: 'una respuesta mala cuenta como buena' },
    'uptime.tags': { en: 'tags', zh: '标签', ja: 'タグ', es: 'etiquetas' },
    'uptime.tagsHint': { en: 'comma separated — “public” puts it on the status page', zh: '用逗号分开 —— 写「public」就上状态页', ja: 'カンマ区切り —— 「public」でステータスページ', es: 'separadas por comas — «public» la lleva a la página de estado' },
    'uptime.of': { en: 'of', zh: '/', ja: '/', es: 'de' },
    'uptime.nothing': { en: 'nothing', zh: '没有', ja: 'なし', es: 'nada' },

    'shell.settings': { en: 'Global settings', zh: '全局设置', ja: 'グローバル設定', es: 'Ajustes globales' },
    'org.title': { en: 'Organizations', zh: '组织', ja: '組織', es: 'Organizaciones' },
    'org.theirs': { en: 'The organizations you belong to', zh: '你属于的组织', ja: '所属する組織', es: 'Las organizaciones a las que perteneces' },
    'org.remove': { en: 'Remove', zh: '移除', ja: '外す', es: 'Quitar' },
    'org.join': { en: 'Join an organization', zh: '加入组织', ja: '組織に参加', es: 'Unirse a una organización' },
    'org.create': { en: 'Create an organization', zh: '建立组织', ja: '組織を作る', es: 'Crear una organización' },
    'org.name': { en: 'The name', zh: '名字', ja: '名前', es: 'El nombre' },
    'org.code': { en: 'The code', zh: '邀请码', ja: 'コード', es: 'El código' },
    'org.code.what': { en: 'Whoever has this code may join — ask the owner for it', zh: '有这串码的人就能加入——向 owner 要', ja: 'このコードを知っていれば参加できます — オーナーに聞いてください', es: 'Quien tenga este código puede unirse — pídelo al propietario' },
    'org.members': { en: 'Members', zh: '成员', ja: 'メンバー', es: 'Miembros' },
    'org.add': { en: 'Add a member', zh: '添加成员', ja: 'メンバーを追加', es: 'Añadir un miembro' },
    'org.account': { en: 'The account', zh: '账号', ja: 'アカウント', es: 'La cuenta' },
    'org.role': { en: 'Role', zh: '角色', ja: '役割', es: 'Rol' },
    'org.role.owner': { en: 'Owner', zh: '拥有者', ja: 'オーナー', es: 'Propietario' },
    'org.role.manager': { en: 'Manager', zh: '管理者', ja: 'マネージャー', es: 'Administrador' },
    'org.role.member': { en: 'Member', zh: '成员', ja: 'メンバー', es: 'Miembro' },
    'org.role.view': { en: 'View only', zh: '只读', ja: '閲覧のみ', es: 'Solo lectura' },
    'org.websites': { en: 'The websites', zh: '它的网站', ja: 'そのサイト', es: 'Sus sitios web' },
    'org.delete': { en: 'Delete this organization', zh: '删除这个组织', ja: 'この組織を削除', es: 'Eliminar esta organización' },
    'org.transfer': { en: 'Move to another organization', zh: '移到别的组织', ja: '別の組織へ移す', es: 'Mover a otra organización' },
    'org.of': { en: 'The organization of this website', zh: '这个网站属于的组织', ja: 'このサイトの組織', es: 'La organización de este sitio web' },
    'org.done': { en: 'Done', zh: '好了', ja: '完了', es: 'Hecho' },
    'keys.title': { en: 'API keys', zh: 'API 密钥', ja: 'API キー', es: 'Claves de API' },
    'keys.what': { en: 'A key is your account’s — it opens the same doors you do', zh: '密钥就是你的账号——它开的是你开的那些门', ja: 'キーはあなたのアカウントです — あなたと同じ扉を開けます', es: 'Una clave es tu cuenta — abre las mismas puertas que tú' },
    'keys.name': { en: 'The name', zh: '名字', ja: '名前', es: 'El nombre' },
    'keys.create': { en: 'Create a key', zh: '生成密钥', ja: 'キーを作る', es: 'Crear una clave' },
    'keys.once': { en: 'Copy it now — it is not shown again', zh: '现在就复制——它只出现这一次', ja: '今すぐコピーしてください — 二度と表示されません', es: 'Cópiala ahora — no se vuelve a mostrar' },
    'keys.used': { en: 'Last used', zh: '上次用', ja: '最終使用', es: 'Último uso' },
    'keys.never': { en: 'never', zh: '没用过', ja: '未使用', es: 'nunca' },
    'shell.hideBar': { en: 'Hide the bar', zh: '收起侧栏', ja: 'サイドバーを隠す', es: 'Ocultar la barra' },
    'shell.showBar': { en: 'Show the bar', zh: '展开侧栏', ja: 'サイドバーを表示', es: 'Mostrar la barra' },
    'shell.logout': { en: 'Log out', zh: '退出登录', ja: 'ログアウト', es: 'Salir' },
    'range.24h': { en: 'Last 24 hours', zh: '最近 24 小时', ja: '過去 24 時間', es: 'Últimas 24 horas' },
    'range.7d': { en: 'Last 7 days', zh: '最近 7 天', ja: '過去 7 日間', es: 'Últimos 7 días' },
    'range.30d': { en: 'Last 30 days', zh: '最近 30 天', ja: '過去 30 日間', es: 'Últimos 30 días' },
    'range.90d': { en: 'Last 90 days', zh: '最近 90 天', ja: '過去 90 日間', es: 'Últimos 90 días' },
    'range.6mo': { en: 'Last 6 months', zh: '最近半年', ja: '過去 6 か月', es: 'Últimos 6 meses' },
    'range.1y': { en: 'Last year', zh: '最近一年', ja: '過去 1 年間', es: 'Último año' },
    'range.2y': { en: 'Last 2 years', zh: '最近两年', ja: '過去 2 年間', es: 'Últimos 2 años' },
    'range.3y': { en: 'Last 3 years', zh: '最近三年', ja: '過去 3 年間', es: 'Últimos 3 años' },
    'range.all': { en: 'Everything', zh: '全部', ja: 'すべて', es: 'Todo' },
    'range.allShort': { en: 'All', zh: '全部', ja: 'すべて', es: 'Todo' },
    'wall.website': { en: 'website', zh: '个站', ja: '件のサイト', es: 'sitio web' },
    'wall.websites': { en: 'websites', zh: '个站', ja: '件のサイト', es: 'sitios web' },
    'shell.secondsAgo': { en: '{n}s ago', zh: '{n} 秒前', ja: '{n} 秒前', es: 'hace {n} s' },
    'shell.minutesAgo': { en: '{n}m ago', zh: '{n} 分钟前', ja: '{n} 分前', es: 'hace {n} min' },
    'shell.hoursAgo': { en: '{n}h ago', zh: '{n} 小时前', ja: '{n} 時間前', es: 'hace {n} h' },
    'shell.apply': { en: 'Apply', zh: '应用', ja: '適用', es: 'Aplicar' },
    'shell.auto': { en: 'Auto', zh: '自动', ja: '自動', es: 'Auto' },
    'shell.unreachable': { en: 'Cannot reach the Sumimi API at ', zh: '连不上 Sumimi 的 API：', ja: 'Sumimi の API に接続できません：', es: 'No se puede llegar a la API de Sumimi en ' },
    'shell.somethingWrong': { en: 'Something went wrong.', zh: '出了点问题。', ja: '問題が発生しました。', es: 'Algo ha salido mal.' },
    'shell.noToken': { en: 'The server did not return a token.', zh: '服务器没有给回令牌。', ja: 'サーバーがトークンを返しませんでした。', es: 'El servidor no devolvió un token.' },
    'shell.filterBy': { en: 'Filter by ', zh: '按这个筛选：', ja: 'これで絞り込む：', es: 'Filtrar por ' },
    'shell.previousHint': { en: 'Draw the previous period over this one', zh: '把上一个周期叠在上面', ja: '前の期間を上に重ねる', es: 'Superponer el periodo anterior' },
    'shell.umamiDone': { en: 'The defaults are the ones Umami has.', zh: '默认已经改成 Umami 那套。', ja: '既定値を Umami と同じにしました。', es: 'Los valores por defecto son los de Umami.' },
    'shell.tvTitleName': { en: 'The big screen', zh: '大屏', ja: '大画面', es: 'La pantalla grande' },
    'shell.csv': { en: 'CSV', zh: 'CSV', ja: 'CSV', es: 'CSV' },
    'shell.csvSection': { en: 'Section', zh: '分区', ja: '区分', es: 'Sección' },
    'shell.csvValue': { en: 'Value', zh: '数值', ja: '値', es: 'Valor' },
    'site.topPages': { en: 'Top pages', zh: '热门页面', ja: '人気ページ', es: 'Páginas principales' },
    'site.referrers': { en: 'Referrers', zh: '来源', ja: 'リファラー', es: 'Referentes' },
    'site.browsers': { en: 'Browsers', zh: '浏览器', ja: 'ブラウザ', es: 'Navegadores' },
    'site.operatingSystems': { en: 'Operating systems', zh: '操作系统', ja: 'OS', es: 'Sistemas operativos' },
    'site.devices': { en: 'Devices', zh: '设备', ja: 'デバイス', es: 'Dispositivos' },
    'site.languages': { en: 'Languages', zh: '语言', ja: '言語', es: 'Idiomas' },
    'site.screens': { en: 'Screens', zh: '屏幕', ja: '画面サイズ', es: 'Pantallas' },
    'site.customEvents': { en: 'Custom events', zh: '自定义事件', ja: 'カスタムイベント', es: 'Eventos personalizados' },
    'metric.avgVisit': { en: 'Avg. visit', zh: '平均停留', ja: '平均滞在', es: 'Visita media' },
    'metric.bounce': { en: 'Bounces', zh: '跳出', ja: 'バウンス', es: 'Rebotes' },
    'filter.page': { en: 'Page', zh: '页面', ja: 'ページ', es: 'Página' },
    'filter.source': { en: 'Source', zh: '来源', ja: 'ソース', es: 'Fuente' },
    'health.batches': { en: 'Batches', zh: '批次', ja: 'バッチ', es: 'Lotes' },
    'health.cores': { en: ' cores', zh: ' 核', ja: ' コア', es: ' núcleos' },
    'health.of': { en: 'of', zh: '共', ja: '/', es: 'de' },
    'health.used': { en: 'used', zh: '已用', ja: '使用', es: 'usado' },
    'health.free': { en: 'free', zh: '剩余', ja: '空き', es: 'libre' },
    'health.machineMemory': { en: 'the machine has', zh: '机器共', ja: 'マシン全体は', es: 'la máquina tiene' },
    'health.total': { en: 'Total', zh: '合计', ja: '合計', es: 'Total' },
    'health.spaceTotal': { en: 'In total', zh: '一共', ja: '合計', es: 'En total' },
    'health.dataShare': { en: 'the data is {share} of the {size} disk', zh: '这些数据占 {size} 盘的 {share}', ja: 'このデータは {size} のディスクの {share} です', es: 'los datos son el {share} del disco de {size}' },
    'health.dataSoFar': { en: 'Only {n} of samples so far', zh: '目前只有 {n} 的采样', ja: 'いまは {n} のサンプルだけ', es: 'Solo hay {n} de muestras' },
    'health.writerNote': { en: 'Dropped and batches are counted since the start.', zh: '丢弃与批次数从启动起累计。', ja: '破棄数とバッチ数は起動から数えています。', es: 'Los descartados y los lotes se cuentan desde el arranque.' },
    'health.droppedInPeriod': { en: 'Dropped in this period', zh: '这段时间丢弃的', ja: 'この期間に破棄', es: 'Descartados en este periodo' },
    'shell.language': { en: 'Language', zh: '语言', ja: '言語', es: 'Idioma' },
    'shell.debug': { en: 'Debug', zh: '调试', ja: 'デバッグ', es: 'Depuración' },
    'shell.report': { en: 'Something is wrong · report it', zh: '有个地方不对 · 报一下', ja: '問題があります · 報告する', es: 'Algo no va bien · informe' },
    'shell.reportCopied': { en: 'Copied — paste it to whoever helps', zh: '已复制 —— 把它粘给帮你的人', ja: 'コピーしました —— 手を貸quire人有貼り付けてください', es: 'Copiado — pégaselo a quien te ayude' },
    'wall.none': { en: 'No websites yet', zh: '还没有网站', ja: 'サイトはまだありません', es: 'Todavía no hay sitios web' },
    'wall.noneHint': { en: 'Add one, point the tracker at it, and the traffic shows up here.', zh: '加一个站，把采集器指过去，流量就会出现在这里。', ja: 'サイトを追加してトラッカーを向けると、ここに流量が出ます。', es: 'Añade uno, apunta el tracker y el tráfico aparecerá aquí.' },
    'wall.add': { en: 'Add the website', zh: '添加这个网站', ja: 'サイトを追加', es: 'Añadir el sitio web' },
    'wall.needName': { en: 'The site needs a name.', zh: '这个站需要一个名字。', ja: 'サイトには名前が必要です。', es: 'El sitio necesita un nombre.' },
    'wall.adding': { en: 'Adding…', zh: '正在添加…', ja: '追加中…', es: 'Añadiendo…' },
    'wall.cannotLoad': { en: 'Could not load the overview', zh: '总览加载失败', ja: '概要を読み込めませんでした', es: 'No se pudo cargar el resumen' },
    'wall.tryAgain': { en: 'Try again', zh: '重试', ja: 'もう一度試す', es: 'Reintentar' },
    'wall.order': { en: 'Drag to change the order', zh: '拖动可以改顺序', ja: 'ドラッグで並べ替えできます', es: 'Arrastra para cambiar el orden' },
    'wall.staleNote': { en: 'Not updated — the last attempt failed', zh: '没有更新 —— 上一次尝试失败了', ja: '更新されていません —— 前回の更新が失敗しました', es: 'Sin actualizar: el último intento falló' },
    'wall.pages': { en: 'Pages', zh: '页面', ja: 'ページ', es: 'Páginas' },
    'wall.sources': { en: 'Sources', zh: '来源', ja: 'ソース', es: 'Fuentes' },
    'wall.regions': { en: 'Regions', zh: '地区', ja: '地域', es: 'Regiones' },
    'wall.open': { en: 'Open ', zh: '打开 ', ja: '開く ', es: 'Abrir ' },
    'wall.tv': { en: 'Screen', zh: '大屏', ja: '大画面', es: 'Pantalla' },
    'wall.previous': { en: 'Pageviews against the previous period', zh: '与上一周期相比的浏览量', ja: '前の期間との比較', es: 'Vistas frente al periodo anterior' },
    'site.cannotLoad': { en: 'Could not load this website', zh: '这个站加载失败', ja: 'このサイトを読み込めませんでした', es: 'No se pudo cargar este sitio web' },
    'site.export': { en: 'Download what is on the screen', zh: '下载屏幕上的内容', ja: '画面の内容をダウンロード', es: 'Descargar lo que está en pantalla' },
    'site.wider': { en: 'Fill the screen', zh: '铺满屏幕', ja: '画面いっぱいに', es: 'Llenar la pantalla' },
    'site.timing': { en: 'How long the queries took', zh: '查询花了多久', ja: 'クエリの所要時間', es: 'Cuánto tardaron las consultas' },
    'site.compare': { en: 'Compare', zh: '对比', ja: '比較', es: 'Comparar' },
    'site.map': { en: 'Where the visitors are', zh: '访客在哪儿', ja: '訪問者がいる場所', es: 'Dónde están los visitantes' },
    'site.mapLoading': { en: 'The map is loading…', zh: '地图正在加载……', ja: '地図を読み込んでいます……', es: 'Cargando el mapa…' },
    'site.mapMissing': { en: 'The map could not be loaded.', zh: '地图没有加载出来。', ja: '地図を読み込めませんでした。', es: 'No se pudo cargar el mapa.' },
    'site.more': { en: 'More', zh: '更多', ja: 'その他', es: 'Más' },
    'site.noCompare': { en: 'There is no earlier period to compare with', zh: '没有更早的周期可比', ja: '比較できる前の期間はありません', es: 'No hay un periodo anterior con el que comparar' },
    'site.removeFilter': { en: 'Remove this filter', zh: '去掉这个筛选', ja: 'このフィルターを外す', es: 'Quitar este filtro' },
    'site.removeFilterOf': { en: 'Remove the ', zh: '去掉 ', ja: ' を外す', es: 'Quitar el filtro de ' },
    'site.clearAll': { en: 'Clear all', zh: '全部去掉', ja: 'すべて外す', es: 'Quitar todo' },
    'site.metrics': { en: 'Summary metrics', zh: '概览', ja: '概要', es: 'Métricas' },
    'site.chartBars': { en: 'Bars', zh: '条形图', ja: '棒グラフ', es: 'Barras' },
    'site.chartLine': { en: 'Line', zh: '折线图', ja: '折れ線', es: 'Línea' },
    'health.wingWork': { en: 'The work', zh: '这活儿', ja: '仕事', es: 'El trabajo' },
    'health.wingMachine': { en: 'The machine', zh: '机器', ja: 'マシン', es: 'La máquina' },
    'health.axisQueue': { en: 'Waiting', zh: '等待中', ja: '待機中', es: 'En cola' },
    'health.axisLoad': { en: 'Load', zh: '负载', ja: '負荷', es: 'Carga' },
    'health.axisDisk': { en: 'Disk', zh: '磁盘', ja: 'ディスク', es: 'Disco' },
    'health.axisMemory': { en: 'Memory', zh: '内存', ja: 'メモリ', es: 'Memoria' },
    'site.overTime': { en: 'Pageviews over time', zh: '浏览量随时间', ja: 'ページビューの推移', es: 'Vistas a lo largo del tiempo' },
    'site.overTimeStacked': { en: 'Visits and visitors over time', zh: '访问与访客随时间', ja: '訪問と訪問者の推移', es: 'Visitas y visitantes a lo largo del tiempo' },
    'site.thisPeriod': { en: 'This period', zh: '本周期', ja: 'この期間', es: 'Este periodo' },
    'site.previousPeriod': { en: 'Previous period', zh: '上一周期', ja: '前の期間', es: 'Periodo anterior' },
    'site.clickToFilter': { en: 'click to filter', zh: '点一下就筛', ja: 'クリックで絞り込み', es: 'haz clic para filtrar' },
    'map.share': { en: 'of the visitors', zh: '占访客', ja: '訪問者のうち', es: 'de los visitantes' },
    'site.noData': { en: 'No data for this period.', zh: '这个周期没有数据。', ja: 'この期間のデータはありません。', es: 'No hay datos en este periodo.' },
    'site.search': { en: 'Search', zh: '搜索', ja: '検索', es: 'Buscar' },
    'site.noMatch': { en: 'Nothing matches.', zh: '没有匹配的。', ja: '一致するものがありません。', es: 'Nada coincide.' },
    'site.sessions': { en: 'Sessions', zh: '会话', ja: 'セッション', es: 'Sesiones' },
    'site.backToSite': { en: 'Back to the site', zh: '回到这个网站', ja: 'このサイトへ戻る', es: 'Volver al sitio' },
    'site.noSessions': { en: 'No sessions in this period.', zh: '这个周期没有会话。', ja: 'この期間のセッションはありません。', es: 'No hay sesiones en este periodo.' },
    'site.eventLog': { en: 'Event log', zh: '事件日志', ja: 'イベントログ', es: 'Registro de eventos' },
    'site.noEvents': { en: 'No custom events in this period.', zh: '这个周期没有自定义事件。', ja: 'この期間のカスタムイベントはありません。', es: 'No hay eventos personalizados en este periodo.' },
    'site.noPageviews': { en: 'No pageviews in this period.', zh: '这个周期没有浏览。', ja: 'この期間のページビューはありません。', es: 'No hay páginas vistas en este periodo.' },
    'site.before': { en: 'the period before: ', zh: '上一个周期：', ja: '前の期間: ', es: 'el periodo anterior: ' },
    'site.time': { en: 'Time', zh: '时间', ja: '時刻', es: 'Hora' },
    'site.url': { en: 'URL', zh: '网址', ja: 'URL', es: 'URL' },
    'site.referrer': { en: 'Referrer', zh: '来源', ja: 'リファラー', es: 'Referente' },
    'site.browser': { en: 'Browser', zh: '浏览器', ja: 'ブラウザ', es: 'Navegador' },
    'site.os': { en: 'OS', zh: '系统', ja: 'OS', es: 'SO' },
    'site.device': { en: 'Device', zh: '设备', ja: 'デバイス', es: 'Dispositivo' },
    'site.region': { en: 'Region', zh: '地区', ja: '地域', es: 'Región' },
    'site.views': { en: 'Views', zh: '访问', ja: 'セッション', es: 'Sesiones' },
    'site.duration': { en: 'Duration', zh: '时长', ja: '滞在時間', es: 'Duración' },
    'site.data': { en: 'Data', zh: '数据', ja: 'データ', es: 'Datos' },
    'metric.pageviews': { en: 'Pageviews', zh: '浏览量', ja: 'ページビュー', es: 'Páginas vistas' },
    'metric.visitors': { en: 'Visitors', zh: '访客', ja: '訪問者', es: 'Visitantes' },
    'metric.views': { en: 'Views', zh: '访问', ja: 'セッション', es: 'Sesiones' },
    'metric.bounces': { en: 'Bounced visits', zh: '跳出次数', ja: '離脱回数', es: 'Visitas que salieron' },
    'table.share': { en: 'Share', zh: '占比', ja: '割合', es: 'Proporción' },
    'metric.bounceRate': { en: 'Bounce rate', zh: '跳出率', ja: '離脱率', es: 'Tasa de rebote' },
    'site.vsPrevious': { en: 'against the previous period', zh: '与上一周期比', ja: '前の期間との比', es: 'frente al periodo anterior' },
    'site.noEarlier': { en: 'no earlier period', zh: '没有上一周期', ja: '前の期間なし', es: 'sin periodo anterior' },
    'site.newTraffic': { en: 'there was no traffic before', zh: '之前没有流量', ja: '以前のトラフィックはありません', es: 'antes no había tráfico' },
    'compare.basis': { en: 'against the {n} before', zh: '与前 {n} 比', ja: '前の {n} と比較', es: 'frente a los {n} anteriores' },
    'unit.hours': { en: '{n} hours', zh: '{n} 小时', ja: '{n} 時間', es: '{n} horas' },
    'unit.days': { en: '{n} days', zh: '{n} 天', ja: '{n} 日', es: '{n} días' },
    'unit.months': { en: '{n} months', zh: '{n} 个月', ja: '{n} か月', es: '{n} meses' },
    'unit.years': { en: '{n} years', zh: '{n} 年', ja: '{n} 年', es: '{n} años' },
    'tv.display': { en: 'What the screen shows', zh: '屏幕显示什么', ja: '画面に表示するもの', es: 'Qué muestra la pantalla' },
    'compare.basisAll': { en: 'everything since the first row', zh: '自最早一行以来的全部', ja: '最初の行からのすべて', es: 'todo desde la primera fila' },
    'shell.signedIn': { en: 'Signed in', zh: '已登录', ja: 'サインイン中', es: 'Sesión iniciada' },
    'metric.duration': { en: 'Avg. visit duration', zh: '平均停留时长', ja: '平均滞在時間', es: 'Duración media de la visita' },
    'tv.none': { en: 'No website to show', zh: '没有可显示的站', ja: '表示するサイトがありません', es: 'No hay ningún sitio web que mostrar' },
    'tv.noneHint': { en: 'Go back to the overview and pick one.', zh: '回总览选一个。', ja: '概要に戻って選んでください。', es: 'Vuelve al resumen y elige uno.' },
    'tv.rotate': { en: 'Move to the next website', zh: '换到下一个站', ja: '次のサイトへ移動', es: 'Pasar al siguiente sitio web' },
    'tv.rotateOff': { en: 'Off', zh: '不轮播', ja: 'オフ', es: 'Sin rotación' },
    'tv.every15': { en: 'Every 15s', zh: '每 15 秒', ja: '15 秒ごと', es: 'Cada 15 s' },
    'tv.every30': { en: 'Every 30s', zh: '每 30 秒', ja: '30 秒ごと', es: 'Cada 30 s' },
    'tv.every60': { en: 'Every 60s', zh: '每 60 秒', ja: '60 秒ごと', es: 'Cada 60 s' },
    'tv.full': { en: 'Full screen', zh: '全屏', ja: '全画面', es: 'Pantalla completa' },
    'tv.config': { en: 'This website’s configuration', zh: '这个网站的配置', ja: 'このサイトの設定', es: 'La configuración de este sitio web' },
    'tv.back': { en: 'Back to the overview', zh: '回总览', ja: '概要へ戻る', es: 'Volver al resumen' },
    'panel.numbers': { en: 'Numbers', zh: '数字', ja: '数値', es: 'Números' },
    'panel.curve': { en: 'Curve', zh: '曲线', ja: '曲線', es: 'Curva' },
    'panel.compare': { en: 'Previous', zh: '上一周期', ja: '前の期間', es: 'Anterior' },
    'panel.pages': { en: 'Pages', zh: '页面', ja: 'ページ', es: 'Páginas' },
    'panel.sources': { en: 'Sources', zh: '来源', ja: 'ソース', es: 'Fuentes' },
    'panel.regions': { en: 'Regions', zh: '地区', ja: '地域', es: 'Regiones' },
    'config.thisSite': { en: 'This website', zh: '这个网站', ja: 'このサイト', es: 'Este sitio web' },
    'config.thisInstance': { en: 'This instance', zh: '这个实例', ja: 'このインスタンス', es: 'Esta instancia' },
    'config.name': { en: 'Name', zh: '名称', ja: '名前', es: 'Nombre' },
    'config.domain': { en: 'Domain', zh: '域名', ja: 'ドメイン', es: 'Dominio' },
    'config.retention': { en: 'Keep the events for (days, 0 = forever)', zh: '保留事件多少天（0 = 永远）', ja: 'イベントの保持日数（0 = 永久）', es: 'Conservar los eventos (días, 0 = para siempre)' },
    'config.regionHeader': { en: 'The header the region comes from', zh: '地区取自哪个请求头', ja: '地域の取得に使うヘッダー', es: 'La cabecera de la que sale la región' },
    'config.whatItKeeps': { en: 'What it keeps', zh: '它保留什么', ja: '保持するもの', es: 'Qué guarda' },
    'config.switchHint': { en: 'A switch left at the default follows the instance.', zh: '留在默认的开关跟着实例。', ja: 'デフォルトのままのスイッチはインスタンスに従います。', es: 'Un interruptor en el valor por defecto sigue a la instancia.' },
    'config.ownView': { en: 'Its own view', zh: '它自己的 view', ja: '自身のビュー', es: 'Su propia vista' },
    'config.window': { en: 'The window it opens with', zh: '它打开时的窗口', ja: '開いたときの期間', es: 'La ventana con la que se abre' },
    'config.panels': { en: 'The panels of its big screen:', zh: '它的大屏显示哪些块：', ja: '大画面の表示項目:', es: 'Los paneles de su pantalla grande:' },
    'config.on': { en: 'On', zh: '开', ja: 'オン', es: 'Activado' },
    'config.off': { en: 'Off', zh: '关', ja: 'オフ', es: 'Desactivado' },
    'config.debugMode': { en: 'Debug mode', zh: '调试模式', ja: 'デバッグモード', es: 'Modo de depuración' },
    'config.debugWhat': { en: 'A page of your own where a region can be picked and collected — off by default', zh: '一个你自己的页面：框一块区域就能把它收起来 —— 默认关着', ja: '自分のページ：領域を選んで集められる —— 初期状態はオフ', es: 'Una página propia donde se puede elegir una región y recogerla — desactivado por defecto' },
    'config.debugHeading': { en: 'Debugging', zh: '调试', ja: 'デバッグ', es: 'Depuración' },
    'config.umami': { en: 'Set the defaults to the ones Umami has', zh: '把默认设成 Umami 那套', ja: 'Umami と同じ既定値にする', es: 'Poner los valores por defecto de Umami' },
    'config.instanceKeeps': { en: 'What it keeps by default', zh: '默认保留什么', ja: '既定で保持するもの', es: 'Qué guarda por defecto' },
    'wall.tvTitle': { en: 'Open on the big screen', zh: '在大屏上打开', ja: '大画面で開く', es: 'Abrir en la pantalla grande' },
    'config.reading': { en: 'Reading the switches…', zh: '正在读开关…', ja: 'スイッチを読み込み中…', es: 'Leyendo los interruptores…' },
    'config.save': { en: 'Save', zh: '保存', ja: '保存', es: 'Guardar' },
    'config.saving': { en: 'Saving…', zh: '正在保存…', ja: '保存中…', es: 'Guardando…' },
    'config.saved': { en: 'Saved.', zh: '已保存。', ja: '保存しました。', es: 'Guardado.' },
    'config.readingNote': {
      en: 'What a website that says nothing gets. The environment is where these start; what is set here wins, and it takes effect at once.',
      zh: '一个没有自己设置的网站会得到什么。这里的环境变量只是起点：这里设的赢，而且立刻生效。',
      ja: '何も設定していない 网站に与えられる値。環境変数が起点で、ここで決めたものが優先され、すぐに反映されます。',
      es: 'Lo que recibe un sitio que no dice nada. Las variables de entorno son el punto de partida; lo que se ponga aquí gana y surte efecto enseguida.'
    },
    'config.none': { en: 'none', zh: '无', ja: 'なし', es: 'ninguno' },
    'config.deployment': { en: 'The deployment\'s', zh: '部署的', ja: 'デプロイの', es: 'La del despliegue' },
    'config.instanceDefault': { en: 'The instance\'s default', zh: '实例的默认', ja: 'インスタンスの既定値', es: 'El valor por defecto de la instancia' },
    'config.namePlaceholder': { en: 'The name of the site', zh: '这个站的名称', ja: 'サイトの名前', es: 'El nombre del sitio web' },
    'health.subtitle': { en: 'What the box the data lives on is doing', zh: '数据所在的那台机器在做什么', ja: 'データが乗っているマシンの様子', es: 'Qué está haciendo la máquina donde viven los datos' },
    'health.writer': { en: 'The writer', zh: '写入器', ja: 'ライター', es: 'El escritor' },
    'health.waiting': { en: 'Waiting', zh: '等待中', ja: '待機中', es: 'En cola' },
    'health.dropped': { en: 'Dropped', zh: '丢弃', ja: '破棄', es: 'Descartados' },
    'health.slowest1': { en: 'The slowest 1%', zh: '最慢的 1%', ja: '最遅の 1%', es: 'El 1 % más lento' },
    'health.window2h': { en: 'The last two hours', zh: '最近两小时', ja: '直近 2 時間', es: 'Las últimas dos horas' },
    'health.window24h': { en: 'The last day', zh: '最近一天', ja: '直近 1 日', es: 'El último día' },
    'health.window7d': { en: 'The last seven days', zh: '最近七天', ja: '直近 7 日', es: 'Los últimos siete días' },
    'health.window30d': { en: 'The last thirty days', zh: '最近三十天', ja: '直近 30 日', es: 'Los últimos treinta días' },
    'health.range2h': { en: '2 h', zh: '2 小时', ja: '2 時間', es: '2 h' },
    'health.range24h': { en: '24 h', zh: '24 小时', ja: '24 時間', es: '24 h' },
    'health.range7d': { en: '7 d', zh: '7 天', ja: '7 日', es: '7 d' },
    'health.range30d': { en: '30 d', zh: '30 天', ja: '30 日', es: '30 d' },
    'health.verdictOk': { en: 'Everything is OK', zh: '一切都好', ja: 'すべて正常です', es: 'Todo está bien' },
    'health.verdictAttention': { en: 'Something needs attention', zh: '有地方需要留意', ja: '確認が必要なことがあります', es: 'Algo necesita atención' },
    'health.verdictDropped': { en: 'The writer dropped {n}', zh: '写入器丢弃了 {n}', ja: 'ライターが {n} 件破棄しました', es: 'El escritor descartó {n}' },
    'health.days': { en: 'days', zh: '天', ja: '日', es: 'días' },
    'health.hours': { en: 'hours', zh: '小时', ja: '時間', es: 'horas' },
    'health.minutes': { en: 'minutes', zh: '分钟', ja: '分', es: 'minutos' },
    'health.threshold': { en: 'the line is where it warns', zh: '这条线是报警的位置', ja: 'この線は警告の位置', es: 'la línea es donde avisa' },
    'health.noSamples': { en: 'No samples yet — the first one is a minute after the start.', zh: '还没有采样 —— 启动一分钟后才有第一条。', ja: 'まだサンプルがありません —— 開始 1 分後に取られます。', es: 'Aún no hay muestras: la primera llega un minuto después de arrancar.' },
    'health.cannotRead': { en: 'The status could not be read.', zh: '读不到实例的状态。', ja: 'インスタンスの状態を読み取れませんでした。', es: 'No se pudo leer el estado de la instancia.' },
    'health.noSamplesRead': { en: 'The samples could not be read.', zh: '采样读不出来。', ja: 'サンプルを読み取れませんでした。', es: 'No se pudieron leer las muestras.' },
    'health.disk': { en: 'The disk the data is on', zh: '数据所在的磁盘', ja: 'データが乗っているディスク', es: 'El disco donde están los datos' },
    'health.memory': { en: 'The memory the process holds', zh: '进程占的内存', ja: 'プロセスの使用メモリ', es: 'La memoria que ocupa el proceso' },
    'health.spaceUsed': { en: 'How much space each website takes', zh: '每个站占了多少空间', ja: 'サイトごとの使用量', es: 'Cuánto ocupa cada sitio' },
    'health.hot': { en: 'Hot', zh: '热存', ja: 'ホット', es: 'Caliente' },
    'health.cold': { en: 'Cold', zh: '冷存', ja: 'コールド', es: 'Frío' },
    'health.busy': { en: 'How busy the machine is', zh: '机器有多忙', ja: 'マシンの忙しさ', es: 'Cuánta carga tiene la máquina' }
  };

  /** The language in force. */
  var language = 'en';

  /**
   * A word, in the language in force.
   * @param {string} key
   * @returns {string}
   */
  function t(key) {
    var row = STRINGS[key];
    if (!row) return key;
    return row[language] || row.en || key;
  }

  /**
   * A string with `{n}` in it, filled in.
   * @param {string} key
   * @param {string} value
   * @returns {string}
   */
  function tp(key, value) {
    return t(key).replace('{n}', value);
  }

  /** Read the language this machine asked for. */
  function readLanguage() {
    try {
      var stored = window.localStorage.getItem('sumimi.lang');
      if (stored && LANGUAGES.some(function (item) { return item.id === stored; })) return stored;
    } catch (e) {
      /* ignore */
    }
    // **The browser's language** ⇒ ⇒ ⇒ (a Chinese browser gets Chinese ⇒
    // ⇒ ⇒ and English is the fallback ✓).
    var asked = (navigator.language || 'en').slice(0, 2).toLowerCase();
    return LANGUAGES.some(function (item) { return item.id === asked; }) ? asked : 'en';
  }

  /** Keep the language on this machine. */
  function writeLanguage(next) {
    try {
      window.localStorage.setItem('sumimi.lang', next);
    } catch (e) {
      /* ignore */
    }
  }

  // --- configuration -------------------------------------------------------

  var TOKEN_KEY = 'sumimi.token';
  var THEME_KEY = 'sumimi.theme';
  var VIEWS_KEY = 'sumimi.views';

  /**
   * The windows the self-check can show, in minutes.
   *
   * **The samples for a month are in the table** ⇒ ⇒ — the instance takes
   * one every minute ⇒ ⇒ and keeps them ⇒ ⇒ — so the window is the reader's
   * to choose ⇒ ⇒, not the screen's to fix ⇒ ⇒.
   */
  var HEALTH_RANGES = [
    { id: '2h', minutes: 120 },
    { id: '24h', minutes: 1440 },
    { id: '7d', minutes: 10080 },
    { id: '30d', minutes: 43200 }
  ];

  /**
   * Time ranges offered by the picker, in milliseconds.
   *
   * The long ones are there because the history is the point: three years of
   * a site's traffic is what a season is measured against.
   */
  var RANGES = [
    { id: '24h', label: 'Last 24 hours', ms: 24 * 60 * 60 * 1000, n: 24, unit: 'h' },
    { id: '7d', label: 'Last 7 days', ms: 7 * 24 * 60 * 60 * 1000, n: 7, unit: 'd' },
    { id: '30d', label: 'Last 30 days', ms: 30 * 24 * 60 * 60 * 1000, n: 30, unit: 'd' },
    { id: '90d', label: 'Last 90 days', ms: 90 * 24 * 60 * 60 * 1000, n: 90, unit: 'd' },
    { id: '6mo', label: 'Last 6 months', ms: 182 * 24 * 60 * 60 * 1000, n: 6, unit: 'mo' },
    { id: '1y', label: 'Last year', ms: 365 * 24 * 60 * 60 * 1000, n: 1, unit: 'y' },
    { id: '2y', label: 'Last 2 years', ms: 730 * 24 * 60 * 60 * 1000, n: 2, unit: 'y' },
    { id: '3y', label: 'Last 3 years', ms: 1095 * 24 * 60 * 60 * 1000, n: 3, unit: 'y' },
    { id: 'all', label: 'Everything', ms: 0, n: 0, unit: 'd' }
  ];

  /**
   * The name of a window, in the language in force.
   * @param {string} id
   * @returns {string}
   */
  function rangeName(id) {
    var row = STRINGS['range.' + id];
    if (!row) return id;
    return row[language] || row.en || id;
  }

  /**
   * The name of the window in force — the same words the menu uses, and the
   * two dates when it is a custom one.
   *
   * **The button and the menu say the same thing** ⇒ ⇒ ⇒ (the button said
   * "30 days" and the menu said "the last 30 days" ⇒ ⇒ ⇒ — two names for
   * one window ⇒ ⇒ ⇒).
   * @returns {string}
   */
  function windowName() {
    if (state.range === 'custom' && state.custom) {
      var from = new Date(state.custom.start);
      var to = new Date(state.custom.end - 24 * 60 * 60 * 1000);
      return from.toLocaleDateString('en-US', { month: 'short', day: 'numeric' }) +
        ' – ' + to.toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' });
    }
    // **A window that is not the present one says its dates** ⇒ ⇒ (the name
    // of the length would be a lie: "the last 30 days" is not what the
    // reader is looking at ⇒ ⇒).
    if (state.offset) {
      var window = rangeWindow();
      var first = new Date(window.start);
      var last = new Date(window.end - 1);
      return first.toLocaleDateString('en-US', { month: 'short', day: 'numeric' }) +
        ' – ' + last.toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' });
    }
    return rangeName(state.range);
  }

  /**
   * The short name of a window, for the buttons: "24h", "7d", "All".
   * @param {string} id
   * @returns {string}
   */
  function rangeShort(id) {
    if (id === 'all') return t('range.allShort');
    return id;
  }

  /**
   * How long a window is, in words — "30 days", "30 天".
   * @param {string} id
   * @returns {string}
   */
  function rangeLength(id) {
    var units = { h: 'hours', d: 'days', mo: 'months', y: 'years' };
    for (var i = 0; i < RANGES.length; i++) {
      if (RANGES[i].id !== id) continue;
      return tp('unit.' + (units[RANGES[i].unit] || 'days'), String(RANGES[i].n));
    }
    return id;
  }

  /**
   * The filters the backend can apply.
   *
   * The backend has had these six dimensions for a long time (`Dimensions` in
   * `sumimi/src/service/storage.rs`); the dashboard had not used them. Clicking a row
   * in a breakdown card is therefore free: the API already answers the
   * filtered question.
   */
  var FILTER_DEFS = [
    { key: 'url', label: 'Page', param: 'url' },
    { key: 'referrer', label: 'Source', param: 'referrer' },
    { key: 'browser', label: t('site.browser'), param: 'browser' },
    { key: 'os', label: t('site.os'), param: 'os' },
    { key: 'device', label: t('site.device'), param: 'device' },
    { key: 'region', label: t('site.region'), param: 'region' }
  ];

  /** How many rows a breakdown table shows. */
  var BREAKDOWN_LIMIT = 15;

  /** How many rows the session / event logs show. */
  var LOG_LIMIT = 25;

  /**
   * **The defaults Umami has.**
   *
   * Measured on a real Umami v2.20.2 instance (7.3 million events,
   * 2023-2026): it keeps the title, the query string, the referrer's
   * path and query, the screen and the language; it keeps the advertising
   * click ids' values; it does not keep the raw address or the raw agent.
   *
   * ⇒ ⇒ **an instance that came from Umami collects the same thing here**,
   * and the numbers do not drift after the migration.
   */
  var UMAMI_DEFAULTS = {
    store_raw: false,
    store_titles: true,
    store_referrer_path: true,
    store_referrer_query: true,
    keep_query: true,
    store_click_ids: true,
    store_coordinates: false,
    store_web_vitals: false,
    store_session_start: true,
    store_language: true,
    store_screen: true,
    session_scope: 'site'
  };

  /**
   * The panels of the big screen — the parts of it that can be turned off.
   *
   * **The code says "tv", the product says 大屏** ⇒ ⇒ ⇒ (the name changed:
   * the screen that shows one website, the whole window, is the 大屏 ⇒ ⇒ ⇒,
   * and the grid of every website is the 总览 ⇒ ⇒ ⇒).
   *
   * Which ones are on is the site's own choice, and it is remembered with the
   * site's view ⇒ ⇒ **the screen is a configuration, not a fixed layout**.
   */
  var PANEL_DEFS = [
    { key: 'numbers', label: 'panel.numbers' },
    { key: 'chart', label: 'panel.curve' },
    { key: 'compare', label: 'site.compare' },
    { key: 'pages', label: 'panel.pages' },
    { key: 'sources', label: 'panel.sources' },
    { key: 'regions', label: 'panel.regions' }
  ];

  /**
   * The name of one panel of the information screen, in the language in force.
   *
   * **The label is resolved when the panel is drawn** ⇒ ⇒ ⇒ (it used to be
   * resolved when the file was read ⇒ ⇒ ⇒ — and the file is read before the
   * language is known ⇒ ⇒ ⇒, so the buttons of the information screen stayed
   * English in every language ⇒ ⇒ ⇒).
   * @param {object} panel
   * @returns {string}
   */
  function panelLabel(panel) {
    return t(panel.label);
  }

  /**
   * The switches of the instance, in words.
   *
   * **The server sends the names and a description in English only** ⇒ ⇒ ⇒
   * (a Chinese page with twelve English rows in it is a page nobody can
   * act on ⇒ ⇒ ⇒). The name stays as it is — it is the name of the setting
   * in the environment too — but the row says what it does.
   */
  var SWITCH_WORDS = {
    store_raw: {
      en: ['The raw address', 'the address and the browser, as they arrive'],
      zh: ['原始地址', '到达时的地址与浏览器信息'],
      ja: ['生のアドレス', '届いたそのままのアドレスとブラウザ'],
      es: ['La dirección original', 'la dirección y el navegador tal como llegan']
    },
    store_titles: {
      en: ['The page title', 'the title of every page that was seen'],
      zh: ['页面标题', '每个被访问页面的标题'],
      ja: ['ページタイトル', '見たページのタイトル'],
      es: ['El título de la página', 'el título de cada página vista']
    },
    store_referrer_path: {
      en: ["The referrer's path", 'the path of the site the visit came from'],
      zh: ['来源路径', '这次访问来自哪个站点'],
      ja: ['リファラーのパス', 'この訪問の由来元のサイト'],
      es: ['La ruta del referring', 'el sitio del que vino la visita']
    },
    store_referrer_query: {
      en: ["The referrer's query", 'the query of the site the visit came from'],
      zh: ['来源查询参数', '来源站点的查询参数'],
      ja: ['リファラーのクエリ', '由来元のサイトのクエリ'],
      es: ['La consulta del referring', 'la consulta del sitio de origen']
    },
    keep_query: {
      en: ['The query string', 'the query of the page that was visited'],
      zh: ['查询字符串', '被访问页面的查询参数'],
      ja: ['クエリ文字列', '访问したページのクエリ'],
      es: ['La cadena de consulta', 'la consulta de la página visitada']
    },
    store_click_ids: {
      en: ['The advertising ids', 'the ids that say the visit came from an ad'],
      zh: ['广告点击 id', '表明这次访问来自广告的 id'],
      ja: ['広告クリック ID', '広告からの訪問を示す ID'],
      es: ['Los identificadores de publicidad', 'los ids que dicen que la visita vino de un anuncio']
    },
    store_coordinates: {
      en: ['The coordinates', 'where the visitor is, down to the city'],
      zh: ['坐标', '访客所在的位置，细到城市'],
      ja: ['座標', '訪問者の場所（都市まで）'],
      es: ['Las coordenadas', 'dónde está el visitante, hasta la ciudad']
    },
    store_web_vitals: {
      en: ['The web vitals', 'how fast the page was'],
      zh: ['网页性能指标', '页面打开得多快'],
      ja: ['Web vitals', 'ページがどれだけ速かったか'],
      es: ['Las métricas web', 'qué tan rápido fue la página']
    },
    store_session_start: {
      en: ["The session's start", 'when the session began, on every row'],
      zh: ['会话起点', '每一行都记下这次会话的开始时间'],
      ja: ['セッション開始', 'すべての行にセッションの開始時刻'],
      es: ['El inicio de la sesión', 'cuándo empezó la sesión, en cada fila']
    },
    store_language: {
      en: ["The visitor's language", 'the language of the browser'],
      zh: ['访客语言', '浏览器使用的语言'],
      ja: ['訪問者の言語', 'ブラウザの言語'],
      es: ['El idioma del visitante', 'el idioma del navegador']
    },
    store_screen: {
      en: ["The screen's size", 'the size of the screen it was seen on'],
      zh: ['屏幕尺寸', '看到它的屏幕有多大'],
      ja: ['画面サイズ', '表示された画面の大きさ'],
      es: ['El tamaño de la pantalla', 'el tamaño de la pantalla donde se vio']
    },
    session_scope: {
      en: ['The scope of the visitor id', 'where the visitor is counted: this site, the whole instance, or a word of your own'],
      zh: ['访客 id 的范围', '访客在哪儿算同一个：这个站、整个实例，或者你自己起的一个名字'],
      ja: ['訪問者 ID の範囲', '訪問者をどこでまとめるか：このサイト、インスタンス全体、または自分の名前'],
      es: ['El ámbito del identificador', 'dónde se cuenta al visitante: este sitio, toda la instancia o un nombre propio']
    }
  };

  /**
   * What a switch is called, and what it does, in the language in force.
   * @param {string} name
   * @returns {{label: string, what: string}|null}
   */
  function switchWords(name) {
    var row = SWITCH_WORDS[name];
    if (!row) return null;
    var words = row[language] || row.en;
    return { label: words[0], what: words[1] };
  }

  /**
   * The icons of the navigation — the names of the icons, not the pictures.
   */
  var NAV_ICONS = {
    wall: 'wall',
    status: 'health',
    settings: 'settings'
  };

  /** How often the wall refreshes itself, in milliseconds. */
  var REFRESH_MS = 30 * 1000;

  /**
   * The kinds of **marked** traffic: the traffic that is not part of the
   * numbers. The dashboard can ask for the kinds it wants to see.
   *
   * They come in groups: picking a group picks all of its kinds.
   *
   * The list is the server's (`MARKER_GROUPS` in `sumimi/src/service/storage.rs`) — a
   * test checks that the two agree.
   */
  var MARKER_GROUPS = [
    { kind: 'dev', label: 'dev' },
    { kind: 'test', label: 'test' },
    {
      kind: 'bot-ai',
      label: 'AI',
      kinds: [
        { kind: 'bot-ai-openai', label: 'OpenAI' },
        { kind: 'bot-ai-anthropic', label: 'Anthropic' },
        { kind: 'bot-ai-perplexity', label: 'Perplexity' },
        { kind: 'bot-ai-apple', label: 'Apple' }
      ]
    },
    {
      kind: 'bot-se',
      label: 'search',
      kinds: [
        { kind: 'bot-se-google', label: 'Google' },
        { kind: 'bot-se-bing', label: 'Bing' },
        { kind: 'bot-se-yandex', label: 'Yandex' },
        { kind: 'bot-se-baidu', label: 'Baidu' },
        { kind: 'bot-se-other', label: 'other' }
      ]
    },
    {
      kind: 'bot-social',
      label: 'social',
      kinds: [
        { kind: 'bot-social-meta', label: 'Meta' },
        { kind: 'bot-social-x', label: 'X' },
        { kind: 'bot-social-linkedin', label: 'LinkedIn' },
        { kind: 'bot-social-messaging', label: 'messaging' }
      ]
    },
    {
      kind: 'bot-other',
      label: 'other',
      kinds: [{ kind: 'bot-other-unknown', label: 'unknown' }]
    }
  ];


  /** The groups of marked traffic and their boxes. */
  var markerGroups = [];

  var state = {
    token: null,
    user: null,
    websites: [],
    /** The website the site view is about; null ⇒ the wall. */
    openSiteId: null,
    /** The organizations the account belongs to — the tenants. */
    orgs: [],
    /** The organization the org page is about; null ⇒ the list. */
    orgId: null,
    /**
     * The window and the comparison **in force**.
     *
     * They belong to whoever is on screen: the wall's, or the site's. The
     * active one is copied in when the view changes and copied back when it
     * is left — that is why the two never fight over one control.
     */
    range: '7d',
    /** The custom window, in milliseconds; null ⇒ the presets. */
    custom: null,
    /**
     * How many periods back the window is.
     *
     * **The arrows move in time, not in length** ⇒ ⇒ — the window before is
     * the same length, one period earlier ⇒ ⇒ (the way the reference does it
     * ⇒ ⇒). Zero is the window that ends now.
     */
    offset: 0,
    // The kinds of marked traffic to count anyway.
    markers: [],
    /** The filters in force: `{ url: '/blog', region: 'US', ... }`. */
    filters: {},
    /** Draw the previous period over the current one. */
    compare: true,
    /** How many screens the wall puts on a row; null ⇒ the wall decides. */
    cols: null,
    /** The wall refreshes itself. */
    autoRefresh: true,
    /** The data of the site view, once it is loaded. */
    site: null,
    /** The page on screen: `wall`, `site`, `settings`, `status` or `tv`. */
    view: 'wall',
    /** Why the status could not be read, when it could not be read. */
    statusError: null,
    /** The left bar is hidden — the wall takes the whole window. */
    sideOff: false,
    /** The information screen: one website, full window, meant for a TV. */
    tv: false,
    /** How often the information screen moves to the next website; 0 = never. */
    tvRotate: 0,
    /** The panels the information screen shows. */
    panels: { numbers: true, chart: true, compare: true, pages: true, sources: true, regions: true },
    /** The chart is bars unless the reader says otherwise. */
    bars: true,
    /** The wall's own view: its window and its comparison. */
    wallView: { range: '7d', custom: null, offset: 0, compare: true },
    /** Each website's own view, by website id. */
    views: {},
    /** The order of the websites on the wall — the instance's own. */
    order: [],
    /** The instance's own health — the self-check. */
    status: null,
    /** When the numbers last arrived (milliseconds) — the wall's truth. */
    lastSuccess: 0,
    /** The websites whose last load failed: they keep their old numbers. */
    failed: {},
    /** Whether the self-check screen is open. */
    statusOpen: false,
    /** The window the self-check shows. */
    statusRange: '24h',
    /** The samples of that window — the verdict is made of them. */
    statusSamples: null,
    /** The servers that are watched — the uptime's own list. */
    uptimeTargets: [],
    /** The kinds of monitor the server can really ask. */
    uptimeKinds: [],
    /** **The target whose own page is open** — `/uptime/<id>`. */
    uptimeTargetId: '',
    /** **The form to add one** — open or not. */
    uptimeAddOpen: false,
    /** **The changes** — the table on the right. */
    uptimeEvents: [],
    /** **The maintenance windows.** */
    uptimeWindows: [],
    /** **The strategies a window can have.** */
    uptimeStrategies: [],
    /** **The monitor's own page's data** — the stats and the addresses. */
    uptimeTarget: null,
    /** **The groups that are folded away** — the reader's own choice. */
    uptimeCollapsed: {},
    /** **The search in the list.** */
    uptimeSearch: '',
    /** **The global's numbers** — the server's. */
    uptimeGlobal: null,
    /** **How many changes the table holds** — the reader asks for more. */
    uptimeEventsLimit: 25,
    /** **The targets that hold other targets** — the groups of the tree. */
    uptimeGroups: [],
    /**
     * **The telemetry page's own state.**
     *
     * **The overview is the window's shape** ⇒ ⇒ — the totals, the buckets and
     * the severities ⇒ ⇒ — and the rest is what the reader asked for on top
     * of it ⇒ ⇒ ⇒.
     */
    otel: {
      /** The whole instance's shape, as the server says it. */
      overview: null,
      /** **The view's own shape** ⇒ ⇒ — what the right side draws ⇒ ⇒ ⇒. */
      viewOverview: null,
      /** The resources — the names are looked up in them. */
      resources: [],
      /** The log records that are on screen. */
      logs: [],
      /** **The spans of the trace that is being followed** ⇒ ⇒ — the chain
       * itself ⇒ ⇒ — and they are facts of their own ⇒ ⇒ (a span is not a
       * log record) ⇒ ⇒ ⇒. */
      spans: [],
      /** The cursor of the next page of logs; null ⇒ there is no more. */
      next: null,
      /** The metric names of the window. */
      metricNames: [],
      /** The series of the metric that is on screen. */
      series: null,
      /** The log records that are opened, by their key. */
      expanded: {},
      /** Whether the page is waiting for the server. */
      loading: false
    },
    /** **The view the telemetry page is about** ⇒ ⇒ — '*' ⇒ the whole
     * instance ⇒ ⇒ ⇒; the services have their own ⇒ ⇒ ⇒. */
    otelView: '*',
    /** **Each view's own filters** ⇒ ⇒ — the search, the severities and the
     * metric belong to the view the reader was on ⇒ ⇒ ⇒. */
    otelViewStates: {},
    /** **The trace the reader is following** ⇒ ⇒ — one request's chain ⇒ ⇒
     * ⇒ — empty ⇒ none ⇒ ⇒ ⇒. */
    otelTrace: '',
    /** The severity bands the reader picked; empty ⇒ all of them. */
    otelSeverities: [],
    /** The text the reader searches the bodies for. */
    otelSearch: '',
    otelFullText: '',
    otelHits: null,
    /** **The row the reader is looking at** ⇒ ⇒ — the log or the span ⇒ ⇒ —
     * ⇒ ⇒ and the panel shows it whole ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelDetail: null,
    /** **The reader's own conditions** ⇒ ⇒ — the filter's own language ⇒ ⇒
     * ⇒ — `http.status_code >= 500 and http.route = /checkout` ⇒ ⇒ ⇒. */
    otelFilter: '',
    /** **The facet** ⇒ ⇒ — the values of one attribute, and their counts ⇒
     * ⇒ ⇒ — and the comparison with the window before ⇒ ⇒ ⇒. */
    otelFacet: { attribute: 'http.route', values: [], attributes: [] },
    /** **The columns the list shows** ⇒ ⇒ — and the ones that are hidden ⇒
     * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelColumns: { time: true, severity: true, service: true, body: true },
    /** **The rows that say the same thing again** ⇒ ⇒ — hidden ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelDenoise: false,
    /** **The keys are wired once** ⇒ ⇒ — the page is drawn again and again ⇒
     * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelKeysWired: false,
    /** **The row the reader is on** ⇒ ⇒ — the keys move it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelSelected: 0,
    /** **The zone the times are shown in** ⇒ ⇒ — `utc` · `local` · the
     * ⇒ ⇒ minutes off ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelTimezone: 'utc',
    /** **The tail** ⇒ ⇒ — the newest rows, as they come ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelTail: false,
    /** **The attribute the series are grouped by** ⇒ ⇒ — none ⇒ ⇒ ⇒ ⇒ ⇒
     * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelGroupBy: '',
    /** **The searches the reader kept** ⇒ ⇒ — the favourites first ⇒ ⇒ ⇒ ⇒
     * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelSaved: [],
    /** **The name the new search is given** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelSavedName: '',
    /** **The reader's own search of the attributes** ⇒ ⇒ — the tree is long ⇒
     * ⇒ ⇒ and they know the one they want ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. */
    otelFacetSearch: '',
    otelCompare: null,
    /** **The chains of the window** ⇒ ⇒ — the trace search ⇒ ⇒ ⇒. */
    otelTraces: [],
    /** The metric whose series is on screen. */
    otelMetric: '',
    /** Which of the two panes of the right column is open: 'logs' or 'metrics'. */
    otelPanel: 'logs',
    /**
     * Whether the instance's debug mode is on.
     *
     * **It is the instance's own switch** ⇒ ⇒ — off by default ⇒ ⇒, and the
     * dashboard shows a way into it only when it is on ⇒ ⇒.
     */
    debug: false,
    /**
     * What went wrong, when something did.
     *
     * **The report button is there only then** ⇒ ⇒ — a reader who is not
     * having trouble never sees it ⇒ ⇒.
     */
    report: null
  };

  // --- what the page knows about itself -------------------------------------
  //
  // **The debugging tools live outside the product** ⇒ ⇒ — so the product only
  // hands over what it already knows ⇒ ⇒ (the state, the requests, the
  // errors) ⇒ ⇒, and the tools do the rest ⇒ ⇒.
  //
  // **Nothing here is a user interface** ⇒ ⇒ — a customer never sees it ⇒ ⇒;
  // it is a small read-only object any script on the page can read ⇒ ⇒.
  var debugLog = {
    /** Every request this page made. */
    requests: [],
    /** The errors the page saw. */
    errors: []
  };

  /**
   * Remember a request — **the address, the answer, and how big it was.**
   * @param {string} path
   * @param {number} status
   * @param {number} bytes
   * @param {number|null} rows
   */
  function recordRequest(path, status, bytes, rows) {
    debugLog.requests.push({
      at: Date.now(),
      path: path,
      status: status,
      bytes: bytes,
      rows: rows
    });
    // **Only the last two hundred are kept** ⇒ ⇒ (a page that sits for days
    // would otherwise grow this without end ⇒ ⇒).
    if (debugLog.requests.length > 200) debugLog.requests.shift();
  }

  /**
   * Something went wrong — **and the reader is told about it.**
   *
   * The report button appears then, and nowhere else ⇒ ⇒ (a reader who is not
   * having trouble never sees it ⇒ ⇒).
   *
   * @param {string} what  what went wrong, in words
   * @param {string} [where]  which request it was
   */
  /**
   * Something in the state changed — **and the trace says what.**
   * @param {string} what
   */
  function noteState(what) {
    trace(what, {
      view: state.view,
      site: state.openSiteId,
      range: state.range,
      offset: state.offset || 0,
      filters: state.filters
    });
  }

  function noteFailure(what, where) {
    state.report = { what: what, where: where || '', at: Date.now() };
    var button = document.getElementById('sumimi-report');
    if (button) button.style.display = '';
  }

  /**
   * The text the reader hands over — **short, and without the internals.**
   *
   * The ids and the request list are for the developers (the debug page
   * gives those) ⇒ ⇒; a reader reports a problem, not the shape of the
   * instance ⇒ ⇒.
   * @returns {string}
   */
  function reportText() {
    var lines = [];
    lines.push('=== sumimi ===');
    lines.push('url: ' + window.location.href);
    if (state.report) {
      lines.push('what: ' + state.report.what);
      if (state.report.where) lines.push('where: ' + state.report.where);
    }
    lines.push('view: ' + state.view + (state.openSiteId ? '   site: ' + state.openSiteId : ''));
    lines.push('version: ' + (document.querySelector('meta[name=sumimi-version]') || {}).content);
    lines.push('browser: ' + navigator.userAgent);
    lines.push('screen: ' + window.innerWidth + '×' + window.innerHeight);
    lines.push('language: ' + language);
    return lines.join('\n');
  }

  // --- the trace ------------------------------------------------------------
  //
  // **The browser's own tools are where a developer looks** ⇒ ⇒ — the console
  // is the sink ⇒ ⇒, and what DevTools cannot know is what the page is
  // *doing* ⇒ ⇒ — so the mode writes that into the console ⇒ ⇒.
  //
  // **Nothing is written unless the mode is on** ⇒ ⇒ (the mode is the
  // instance's own switch ⇒ ⇒).

  /** Whether the trace is on — the instance's own switch. */
  var traceOn = false;

  /**
   * Write a line of the trace.
   * @param {string} label
   * @param {*} [detail]
   */
  function trace(label, detail) {
    if (!traceOn) return;
    if (detail === undefined) console.log('[sumimi] ' + label);
    else console.log('[sumimi] ' + label, detail);
  }

  /**
   * The console's handle on the page — **`sumimi()` in the console.**
   *
   * It prints the requests as a table ⇒ ⇒ (DevTools shows it as one ✓) and
   * hands back the state object ⇒ ⇒.
   * @returns {object}
   */
  function installConsoleHelper() {
    window.sumimi = function () {
      var debug = window.SUMIMI_DEBUG;
      console.log('%c sumimi ', 'background:#ff8a3d;color:#0b1220;font-weight:600');
      if (!debug) {
        console.log('the page has not handed over its state yet');
        return null;
      }
      console.log('%cstate', 'color:#ff8a3d', debug.state);
      console.log('%ctiming', 'color:#ff8a3d', debug.timing);
      console.table(debug.requests.slice(-30).reverse());
      if (debug.errors.length) console.warn('%cerrors', 'color:#ff6b81', debug.errors);
      return debug;
    };

    // **DevTools can draw our objects as a tree** ⇒ ⇒ — a formatter of our
    // own ⇒ ⇒ (the console's own way of showing an object is a wall of text
    // ⇒ ⇒).
    if (window.devtoolsFormatters) {
      window.devtoolsFormatters.define('sumimi', function (object) {
        var rows = [];
        Object.keys(object).forEach(function (key) {
          var value = object[key];
          rows.push({
            key: key,
            value: typeof value === 'object' && value !== null ? JSON.stringify(value) : String(value)
          });
        });
        return rows;
      });
    }
  }

  /**
   * The debug object — **what the page knows about itself.**
   *
   * It is read by the console (`sumimi()`) and by the tools ⇒ ⇒.
   */
  function installDebugObject() {
    window.SUMIMI_DEBUG = {
      /** The state in force: the view, the window, the filters. */
      get state() {
        var window = rangeWindow();
        return {
          view: state.view,
          site: state.openSiteId,
          range: state.range,
          offset: state.offset || 0,
          window: { start: window.start, end: window.end },
          granularity: granularity(),
          filters: state.filters,
          compare: state.compare,
          bars: state.openSiteId ? !!(viewOf(state.openSiteId).bars) : true,
          language: language,
          theme: document.documentElement.getAttribute('data-theme') || 'dark'
        };
      },
      /** Every request this page made. */
      get requests() {
        return debugLog.requests.slice();
      },
      /** The errors the page saw. */
      get errors() {
        return debugLog.errors.slice();
      },
      /** The timing: how many requests, the slowest, the whole screen. */
      get timing() {
        return {
          count: lastLoad.count,
          serverMs: lastLoad.server,
          totalMs: lastLoad.total
        };
      },
      /** The browser and the screen. */
      get browser() {
        return {
          userAgent: navigator.userAgent,
          width: window.innerWidth,
          height: window.innerHeight,
          ratio: window.devicePixelRatio,
          language: navigator.language
        };
      }
    };

    // **The errors the page saw** ⇒ ⇒ — a page that throws says nothing on
    // its own ⇒ ⇒, and this is the only place that knows ⇒ ⇒.
    window.addEventListener('error', function (event) {
      debugLog.errors.push({
        at: Date.now(),
        what: 'error',
        message: event.message || String(event.error || ''),
        where: (event.filename || '') + ':' + (event.lineno || 0)
      });
      console.error('[sumimi] ' + (event.message || String(event.error || '')));
      noteFailure(event.message || String(event.error || ''), 'a script');
    });
    window.addEventListener('unhandledrejection', function (event) {
      var reason = event.reason;
      var message = (reason && reason.message) ? reason.message : String(reason);
      debugLog.errors.push({
        at: Date.now(),
        what: 'unhandled rejection',
        message: message,
        where: ''
      });
      console.error('[sumimi] unhandled rejection: ' + message);
      noteFailure(message, 'a promise');
    });

    installConsoleHelper();
  }

  /** Root element; the backend's HTML shell provides `<div id="app">`. */
  var root = document.getElementById('app') || document.body;

  /** The configuration layer's root; created on demand. */
  var configRoot = null;

  /** The wall's root; created by `renderShell`. */
  var wallRoot = null;

  /** The wall's data: `{ websiteId: { stats, series, pages, referrers, regions } }`. */
  var wallData = {};

  /** The timer that refreshes the wall. */
  var refreshTimer = null;

  /** The website being dragged, and the drag that just happened. */
  var dragging = null;
  var dragMoved = false;

  /** The numbers of the website on the information screen. */
  var tvData = null;

  /** The timer that moves the information screen to the next website. */
  var tvTimer = null;

  /** The bar at the top of the window that shows the loading. */
  var loadBar = null;

  /** How the chart being drawn is cut — `auto`, `hour`, `day` or `minute`. */
  var chartKind = 'auto';

  /**
   * What the last load cost: how many queries it asked, how long the slowest
   * one took on the server, and how long the whole thing took here.
   *
   * The server's number is the one that is shown — it is measured where the
   * work happens, so it is the ruler two engines are compared by.
   */
  var lastLoad = { count: 0, server: 0, total: 0 };

  // --- small helpers -------------------------------------------------------

  /**
   * Resolve the API base URL from the environment.
   * @returns {string}
   */
  function resolveApiUrl() {
    var candidate = '';

    if (typeof window.SUMIMI_API_URL === 'string' && window.SUMIMI_API_URL) {
      candidate = window.SUMIMI_API_URL;
    }

    if (!candidate) {
      try {
        var params = new URLSearchParams(window.location.search);
        candidate = params.get('api') || '';
      } catch (e) {
        candidate = '';
      }
    }

    if (!candidate) {
      var meta = document.querySelector('meta[name="sumimi-api-url"]');
      candidate = (meta && meta.getAttribute('content')) || '';
    }

    if (!candidate) {
      // Same-origin: the backend serves both the page and the API.
      candidate = window.location.origin;
    }

    return candidate.replace(/\/+$/, '');
  }

  /** The API base URL: no trailing slash. */
  var API_URL = resolveApiUrl();

  /**
   * **The tags that are drawn, not written** — a picture is made of these,
   * and `document.createElement` does not make them: it makes an unknown
   * HTML element with the same name, and the browser draws nothing.
   */
  var SVG_NS = 'http://www.w3.org/2000/svg';
  var SVG_TAGS = {
    svg: true,
    polyline: true,
    polygon: true,
    path: true,
    circle: true,
    ellipse: true,
    rect: true,
    line: true,
    text: true,
    g: true
  };

  /**
   * Create an element.
   * @param {string} tag
   * @param {object} [attrs]  properties set on the element (class, text, ...)
   * @param {Array} [children]
   * @returns {HTMLElement}
   */
  function el(tag, attrs, children) {
    var drawn = !!SVG_TAGS[tag];
    var node = drawn ? document.createElementNS(SVG_NS, tag) : document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        var value = attrs[key];
        if (value === null || value === undefined || value === false) return;
        if (key === 'text') {
          node.textContent = String(value);
        } else if (key === 'html') {
          node.innerHTML = String(value);
        } else if (key === 'class') {
          // **A drawn thing has no `className`** — the property is read-only
          // there, so the name goes in as an attribute.
          if (drawn) node.setAttribute('class', String(value));
          else node.className = String(value);
        } else if (key.indexOf('on') === 0 && typeof value === 'function') {
          node.addEventListener(key.slice(2), value);
        } else {
          node.setAttribute(key, value === true ? '' : String(value));
        }
      });
    }
    (children || []).forEach(function (child) {
      if (child === null || child === undefined) return;
      node.appendChild(typeof child === 'string' ? document.createTextNode(child) : child);
    });
    return node;
  }

  /** Remove every child of a node. */
  function clear(node) {
    while (node && node.firstChild) node.removeChild(node.firstChild);
  }

  /**
   * Format a number with thousands separators.
   * @param {number} value
   * @returns {string}
   */
  function num(value) {
    if (value === null || value === undefined || isNaN(value)) return '0';
    return Number(value).toLocaleString('en-US');
  }

  /**
   * A number with **at most four significant digits**: **9,876 · 64.4K ·
   * 2.2M**.
   *
   * **Under ten thousand it is written out** ⇒ ⇒ ⇒ (that is four digits ⇒ ⇒
   * ⇒ — and a number a reader can count on) ⇒ ⇒ ⇒; **above it, it is
   * abbreviated** ⇒ ⇒ ⇒ (nine digits of a fifty-pixel font do not fit on a
   * screen ⇒ ⇒ ⇒).
   *
   * **The exact number is in the tooltip** ⇒ ⇒ ⇒ (the abbreviation never
   * costs the truth ⇒ ⇒ ⇒ — it only saves the width ⇒ ⇒ ⇒).
   *
   * @param {number} value
   * @returns {string}
   */
  function smartNum(value) {
    var number = Number(value);
    if (!isFinite(number)) return '0';
    if (Math.abs(number) < 10000) return num(number);
    return compactNum(number);
  }

  /**
   * A number, short: **1.2M, 985K, 312**.
   *
   * **On the big screen the numbers are the width of the screen** ⇒ ⇒ ⇒
   * ("2,247,853" is nine characters of a fifty-pixel font ⇒ ⇒ ⇒ — five of
   * them do not fit on a window ⇒ ⇒ ⇒ and the last one covers the one
   * before it ⇒ ⇒ ⇒).
   *
   * @param {number} value
   * @returns {string}
   */
  function compactNum(value) {
    var number = Number(value);
    if (!isFinite(number)) return '0';
    var sign = number < 0 ? '-' : '';
    var absolute = Math.abs(number);
    if (absolute < 1000) return sign + String(Math.round(absolute));
    if (absolute < 1000000) {
      var thousands = absolute / 1000;
      return sign + (thousands >= 100 ? Math.round(thousands) : Math.round(thousands * 10) / 10) + 'K';
    }
    if (absolute >= 1000000000) {
      var billions = absolute / 1000000000;
      return sign + (billions >= 100 ? Math.round(billions) : Math.round(billions * 10) / 10) + 'B';
    }
    var millions = absolute / 1000000;
    return sign + (millions >= 100 ? Math.round(millions) : Math.round(millions * 10) / 10) + 'M';
  }

  /**
   * Format a duration in seconds as `1h 2m 3s`.
   * @param {number} seconds
   * @returns {string}
   */
  function duration(seconds) {
    var total = Math.max(0, Math.round(Number(seconds) || 0));
    var h = Math.floor(total / 3600);
    var m = Math.floor((total % 3600) / 60);
    var s = total % 60;
    if (h > 0) return h + 'h ' + m + 'm';
    if (m > 0) return m + 'm ' + s + 's';
    return s + 's';
  }

  /**
   * Format a timestamp for display. The backend sends naive UTC timestamps like
   * `2026-11-03T18:00:00` (no zone), so they are read as UTC and shown in the
   * viewer's local zone.
   * @param {string} value
   * @returns {string}
   */
  function time(value) {
    if (!value) return '—';
    var text = String(value);
    if (!/[zZ]|[+-]\d{2}:?\d{2}$/.test(text)) text += 'Z';
    var date = new Date(text);
    if (isNaN(date.getTime())) return String(value);
    return date.toLocaleString('en-US', {
      year: 'numeric',
      month: 'short',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit'
    });
  }

  /**
   * Shorten a URL for a table cell.
   * @param {string} value
   * @returns {string}
   */
  function shortUrl(value) {
    if (!value) return '—';
    var text = String(value);
    return text.length > 60 ? text.slice(0, 57) + '…' : text;
  }

  /** Escape-free text node helper for table cells. */
  function cell(text, className) {
    return el('td', {
      text: text === null || text === undefined || text === '' ? '—' : String(text),
      class: className || ''
    });
  }

  /**
   * A date as `<input type="date">` wants it: `YYYY-MM-DD`, in the viewer's
   * own zone.
   * @param {Date} date
   * @returns {string}
   */
  function dateInput(date) {
    var month = String(date.getMonth() + 1);
    var day = String(date.getDate());
    if (month.length < 2) month = '0' + month;
    if (day.length < 2) day = '0' + day;
    return date.getFullYear() + '-' + month + '-' + day;
  }

  /** The label of a kind of marked traffic. */
  function labelOf(kind) {
    for (var i = 0; i < MARKER_GROUPS.length; i++) {
      var group = MARKER_GROUPS[i];
      if (group.kind === kind) return group.label;
      var kinds = group.kinds || [];
      for (var j = 0; j < kinds.length; j++) {
        if (kinds[j].kind === kind) return kinds[j].label;
      }
    }
    return kind;
  }

  /** The filter definition of a key. */
  function filterDef(key) {
    for (var i = 0; i < FILTER_DEFS.length; i++) {
      if (FILTER_DEFS[i].key === key) return FILTER_DEFS[i];
    }
    return null;
  }

  /** Bring the boxes in line with what is picked. */
  function syncMarkerBoxes() {
    markerGroups.forEach(function (group) {
      group.children.forEach(function (child) {
        child.box.checked = state.markers.indexOf(child.leaf) !== -1;
      });
      var on = group.leaves.filter(function (leaf) {
        return state.markers.indexOf(leaf) !== -1;
      }).length;
      group.box.checked = on === group.leaves.length;
      group.box.indeterminate = on > 0 && on < group.leaves.length;
    });
  }

  // --- API -----------------------------------------------------------------

  /**
   * An error with a status code and a message meant for humans.
   * @param {string} message
   * @param {number} [status]
   */
  function ApiError(message, status) {
    this.name = 'ApiError';
    this.message = message;
    this.status = status || 0;
  }
  ApiError.prototype = Object.create(Error.prototype);
  ApiError.prototype.constructor = ApiError;

  /**
   * Perform an API request.
   * @param {string} path      path relative to the API base
   * @param {object} [options] { method, body, auth }
   * @returns {Promise<any>}
   */
  function request(path, options) {
    var opts = options || {};
    var headers = { Accept: 'application/json' };

    if (opts.body !== undefined) headers['Content-Type'] = 'application/json';

    if (opts.auth !== false && state.token) {
      headers.Authorization = 'Bearer ' + state.token;
    }

    var started = Date.now();

    return fetch(API_URL + path, {
      method: opts.method || 'GET',
      headers: headers,
      body: opts.body === undefined
        ? undefined
        : (typeof opts.body === 'string' ? opts.body : JSON.stringify(opts.body)),
      credentials: 'omit',
      mode: 'cors'
    }).then(function (response) {
      // The server says how long its own work took.
      var serverMs = parseInt(response.headers.get('x-sumimi-query-ms') || '', 10);

      return response.text().then(function (text) {
        var payload = null;
        if (text) {
          try {
            payload = JSON.parse(text);
          } catch (e) {
            payload = null;
          }
        }

        if (response.status === 401) {
          // **A silent refresh, once** ⇒ ⇒ ⇒ the token is refreshed and the
          // request is retried ⇒ ⇒ ⇒ (a wall that sits for a week must not
          // land on a login form nobody can fill in ✓ ⇒ ⇒ ⇒ and a hiccup
          // that answers 401 once does not log anybody out ✓).
          if (!opts._retried && state.token) {
            return refreshToken().then(function (token) {
              if (!token) throw new ApiError(t('login.expired'), 401);
              state.token = token;
              writeToken(token);
              var retry = options || {};
              retry._retried = true;
              return request(path, retry);
            });
          }
          throw new ApiError(t('login.expired'), 401);
        }

        if (!response.ok) {
          var message = (payload && payload.error) || ('Request failed (' + response.status + ')');
          throw new ApiError(String(message), response.status);
        }

        lastLoad.count += 1;
        if (!isNaN(serverMs) && serverMs > lastLoad.server) lastLoad.server = serverMs;
        // **The request is remembered** ⇒ ⇒ (the tools read it ⇒ ⇒).
        var rows = Array.isArray(payload) ? payload.length : null;
        // **The size of the answer** ⇒ ⇒ — the server says it when it can
        // ⇒ ⇒ (the answer travels compressed ⇒ ⇒, so the length of the text
        // is not always what went over the wire ⇒ ⇒ ⇒).
        var wire = parseInt(response.headers.get('content-length') || '', 10);
        var bytes = isNaN(wire) ? (text ? text.length : 0) : wire;
        recordRequest(path, response.status, bytes, rows);

        // **The trace says what came back** ⇒ ⇒ — the path, the status, the
        // size, the rows and the time the server took ⇒ ⇒.
        trace('← ' + response.status + ' ' + path, {
          bytes: bytes,
          rows: rows,
          serverMs: isNaN(serverMs) ? null : serverMs
        });
        // **And the Performance panel has it too** ⇒ ⇒ (a mark per request ⇒
        // ⇒ — the browser draws the timeline ⇒ ⇒).
        if (window.performance && performance.mark) {
          performance.mark('sumimi ' + response.status + ' ' + path);
        }

        return payload;
      });
    }).catch(function (error) {
      if (error instanceof ApiError) {
        // **A request that failed is something that went wrong** ⇒ ⇒ (the
        // reader is told about it ⇒ ⇒ — and the report button appears ⇒ ⇒).
        noteFailure(error.message || String(error.status || ''), path);
        trace('✗ ' + path, error.message || String(error.status || ''));
        throw error;
      }
      // Network failure, CORS, DNS, offline...
      noteFailure(t('shell.unreachable') + API_URL + '.', path);
      throw new ApiError(t('shell.unreachable') + API_URL + '.', 0);
    });
  }

  // --- the window ----------------------------------------------------------

  /** The window in force: `{ start, end }` in milliseconds. */
  function rangeWindow() {
    if (state.range === 'custom' && state.custom) {
      return { start: state.custom.start, end: state.custom.end };
    }
    // **Everything**: from the first row there ever was.
    //
    // **The window says it is unbounded** ⇒ ⇒ — the reader asked for
    // everything ⇒ ⇒, not for the epoch ⇒ ⇒ — so the chart knows that the
    // strip is the data's own extent ⇒ ⇒ (and not fifty-six years of
    // nothing ⇒ ⇒).
    if (state.range === 'all') {
      return { start: 0, end: Date.now(), everything: true };
    }
    var range = currentRange();
    var end = Date.now();
    // **The window that is `back` periods behind the present one** ⇒ ⇒ — the
    // same length, further away ⇒ ⇒ (the arrows move in time ⇒ ⇒).
    var back = state.offset || 0;
    return { start: end - range.ms * (back + 1), end: end - range.ms * back };
  }

  /**
   * The window before it — the same length, immediately before.
   *
   * **There is none for "everything"**: there is no period before all of it,
   * so the comparison is not offered.
   */
  function previousWindow() {
    if (state.range === 'all') return null;
    var window = rangeWindow();
    var span = window.end - window.start;
    return { start: window.start - span, end: window.start };
  }

  /** Whether the window in force has a period before it to compare with. */
  function hasComparison() {
    // **The comparison is always there** ⇒ ⇒ ⇒ (it was a button that said
    // "compare" and nothing else ⇒ ⇒ ⇒ — and a reader could not tell what
    // it compared ⇒ ⇒ ⇒; the chart says which period it draws over this one
    // ⇒ ⇒ ⇒, and the tiles say the change in numbers ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    // **There is no earlier period for "everything"** ⇒ ⇒ ⇒.
    return state.range !== 'all';
  }

  // --- the views ------------------------------------------------------------

  /**
   * A website's own view: its window, its comparison, its panels.
   *
   * It is remembered per website, so clicking a site gives you the view you
   * left it in — not the wall's.
   */
  function viewOf(siteId) {
    if (!state.views[siteId]) {
      state.views[siteId] = {
        range: state.wallView.range,
        custom: state.wallView.custom,
        offset: 0,
        compare: true,
        panels: { numbers: true, chart: true, compare: true, pages: true, sources: true, regions: true },
        /** The chart is bars unless the reader says otherwise. */
        bars: true
      };
    }
    return state.views[siteId];
  }

  /** The view that is on screen: the wall's, or a site's. */
  function currentView() {
    return state.openSiteId ? viewOf(state.openSiteId) : state.wallView;
  }

  /** Put a view's values into the state — it is the one on screen now. */
  function useView(view) {
    state.range = view.range;
    state.custom = view.custom;
    state.offset = view.offset || 0;
    state.compare = view.compare;
    if (view.panels) state.panels = view.panels;
  }

  /** Take the values on screen back into a view, and remember them. */
  function saveView(view) {
    if (!view) return;
    view.range = state.range;
    view.custom = state.custom;
    view.offset = state.offset || 0;
    view.compare = state.compare;
    view.panels = state.panels;
    writeViews();
  }

  /** Remember the views on this machine. */
  function writeViews() {
    try {
      window.localStorage.setItem(VIEWS_KEY, JSON.stringify(state.views));
    } catch (e) {
      /* private mode: the views simply do not survive a reload */
    }
  }

  /** Read the views from this machine. */
  function readViews() {
    try {
      var raw = window.localStorage.getItem(VIEWS_KEY);
      var parsed = raw ? JSON.parse(raw) : null;
      if (parsed && typeof parsed === 'object') return parsed;
    } catch (e) {
      /* ignore */
    }
    return {};
  }

  /** The currently selected range object. */
  function currentRange() {
    for (var i = 0; i < RANGES.length; i++) {
      if (RANGES[i].id === state.range) return RANGES[i];
    }
    return RANGES[0];
  }

  /**
   * Build a stats query string for the current window, the marked traffic and
   * the filters.
   * @param {object} [window]  the window; the current one by default
   * @returns {string}
   */
  function statsQuery(window) {
    var w = window || rangeWindow();
    var query = '?startAt=' + w.start + '&endAt=' + w.end;

    if (state.markers.length) {
      query += '&markers=' + encodeURIComponent(state.markers.join(','));
    }

    FILTER_DEFS.forEach(function (def) {
      var value = state.filters[def.key];
      if (value) query += '&' + def.param + '=' + encodeURIComponent(value);
    });

    return query;
  }

  // --- storage -------------------------------------------------------------

  /**
   * Read the dashboard's own admin token from localStorage.
   * This is the dashboard credential, unrelated to the tracker, which stores nothing.
   */
  function readToken() {
    try {
      return window.localStorage.getItem(TOKEN_KEY) || null;
    } catch (e) {
      return null;
    }
  }

  /** Write the admin token to localStorage. */
  function writeToken(token) {
    try {
      window.localStorage.setItem(TOKEN_KEY, token);
    } catch (e) {
      /* private mode: the session simply will not survive a reload */
    }
  }

  /** Forget the admin token. */
  function clearToken() {
    try {
      window.localStorage.removeItem(TOKEN_KEY);
    } catch (e) {
      /* ignore */
    }
  }

  /** Whether the bar on the left is hidden. */
  function readSide() {
    // **On a phone the bar starts closed** ⇒ ⇒ ⇒ (it is over the content
    // there ⇒ ⇒ ⇒ and it would hide the wall ⇒ ⇒ ⇒ — and the state that was
    // stored came from a wider screen ⇒ ⇒ ⇒, where the bar stands beside the
    // content ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    if (window.innerWidth <= 760) return true;
    try {
      var stored = window.localStorage.getItem('sumimi.side');
      if (stored) return stored === 'off';
    } catch (e) {
      /* fall through */
    }
    return false;
  }

  /** Keep the bar's state on this machine. */
  function writeSide() {
    try {
      window.localStorage.setItem('sumimi.side', state.sideOff ? 'off' : 'on');
    } catch (e) {
      /* ignore */
    }
  }

  /**
   * Read the pinned theme: `dark` or `light`.
   *
   * **Dark is the default**: the dashboard is an instrument panel, and that is
   * what it looks like. The light one is the same three hues on a cool slate.
   */
  function readTheme() {
    try {
      var theme = window.localStorage.getItem(THEME_KEY);
      return theme === 'light' ? 'light' : 'dark';
    } catch (e) {
      return 'dark';
    }
  }

  /** Pin the theme. */
  function writeTheme(theme) {
    try {
      window.localStorage.setItem(THEME_KEY, theme);
    } catch (e) {
      /* ignore */
    }
  }

  // --- the URL -------------------------------------------------------------

  /**
   * **Whether the address named the page** ⇒ ⇒ — so the boot-time path
   * sniffing knows that the address already said which page it is ⇒ ⇒.
   */
  var hashView = false;

  /**
   * Read the state the URL carries.
   *
   * The hash holds what a reader would want to share: the site, the window,
   * the filters and the layout. It never holds anything secret — the token
   * stays in localStorage.
   */
  function readHashState() {
    var hash = window.location.hash || '';
    if (!hash) return;

    var params = {};
    hash.replace(/^#/, '').split('&').forEach(function (pair) {
      if (!pair) return;
      var parts = pair.split('=');
      var key = decodeURIComponent(parts[0] || '');
      var value = decodeURIComponent(parts.slice(1).join('=') || '');
      if (!key) return;
      if (key === 'f') {
        // `f=region:US` — the kind and the value.
        var colon = value.indexOf(':');
        if (colon > 0) {
          var kind = value.slice(0, colon);
          if (filterDef(kind)) state.filters[kind] = value.slice(colon + 1);
        }
        return;
      }
      params[key] = value;
    });

    if (params.site) state.openSiteId = params.site;
    if (params.org) state.orgId = params.org;
    if (params.view) {
      state.view = params.view;
      // **The address named the page** — so the path does not get to name it
      // again at boot.
      hashView = true;
    }
    // **The uptime's own keys** — its file owns them (the filters, the search,
    // the fold).
    if (uptime.readHash) uptime.readHash(params);
    if (state.view === 'tv') state.tv = true;

    // **The telemetry page's own state** ⇒ ⇒ — the service, the severities
    // and the text are what a reader would want to share ⇒ ⇒ ⇒.
    // **The selection has its own key** ⇒ ⇒ — `view` is the panel's page
    // ⇒ ⇒ ⇒ — and two of them in one address would take the last one ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if (params.sel) state.otelView = params.sel;
    if (params.ft) state.otelFullText = params.ft;
    if (params.attr) state.otelFacet.attribute = params.attr;
    if (params.attrs) state.otelFacetSearch = params.attrs;
    if (params.denoise) state.otelDenoise = params.denoise === '1';
    if (params.group) state.otelGroupBy = params.group;
    if (params.zone) state.otelTimezone = params.zone;
    if (params.notime) state.otelColumns.time = false;
    if (params.nosvc) state.otelColumns.service = false;
    if (params.window) {
      var bounds = params.window.split(',');
      var from = Number(bounds[0]);
      var to = Number(bounds[1]);
      if (isFinite(from) && isFinite(to) && to > from) {
        state.otel.window = { start: from, end: to };
        state.otel.windowRange = null;
      }
    }
    if (params.sev) {
      state.otelSeverities = params.sev.split(',').map(function (value) {
        return parseInt(value, 10);
      }).filter(function (value) {
        return !isNaN(value) && value > 0;
      });
    }
    if (params.q) state.otelSearch = params.q;
    if (params.filter) state.otelFilter = params.filter;
    if (params.trace) state.otelTrace = params.trace;
    if (params.metric) state.otelMetric = params.metric;
    if (params.panel === 'metrics') state.otelPanel = 'metrics';

    // **The window in the URL belongs to whoever is on screen**: the site's,
    // when a site is open, and the wall's otherwise.
    var view = state.openSiteId ? viewOf(state.openSiteId) : state.wallView;

    if (params.range && (params.range === 'custom' || currentRangeById(params.range))) {
      view.range = params.range;
      view.custom = null;
    }
    if (params.from && params.to) {
      var from = parseInt(params.from, 10);
      var to = parseInt(params.to, 10);
      if (!isNaN(from) && !isNaN(to)) {
        view.range = 'custom';
        view.custom = { start: from, end: to };
      }
    }
    if (params.compare === '0') view.compare = false;
    if (params.offset) {
      // **How many periods back the window is** ⇒ ⇒ (the arrows move in time
      // ⇒ ⇒ — so the URL has to carry it ⇒ ⇒).
      var offset = parseInt(params.offset, 10);
      if (!isNaN(offset) && offset > 0) view.offset = offset;
    }
    useView(view);

    if (params.cols) {
      var cols = parseInt(params.cols, 10);
      if (cols >= 1 && cols <= 3) state.cols = cols;
      else state.cols = null;
    }
    if (params.view === 'tv') state.tv = true;
    if (params.rotate) {
      var rotate = parseInt(params.rotate, 10);
      if (!isNaN(rotate) && rotate >= 0) state.tvRotate = rotate;
    }
  }

  /** The range object of an id, or null. */
  function currentRangeById(id) {
    for (var i = 0; i < RANGES.length; i++) {
      if (RANGES[i].id === id) return RANGES[i];
    }
    return null;
  }

  /** Write the state the URL carries. */
  function writeHashState() {
    var parts = [];

    if (state.view && state.view !== 'wall') parts.push('view=' + state.view);
    if (state.tv) parts.push('view=tv');
    if (state.openSiteId) parts.push('site=' + encodeURIComponent(state.openSiteId));
    if (state.orgId) parts.push('org=' + encodeURIComponent(state.orgId));
    // **The view on screen** — the uptime's own (the global is the default).
    if (state.tvRotate) parts.push('rotate=' + state.tvRotate);
    if (state.range === 'custom' && state.custom) {
      parts.push('range=custom');
      parts.push('from=' + state.custom.start);
      parts.push('to=' + state.custom.end);
    } else {
      parts.push('range=' + state.range);
      if (state.offset) parts.push('offset=' + state.offset);
    }
    if (state.cols) parts.push('cols=' + state.cols);
    // **The uptime's own keys** — its file owns them.
    if (uptime.hashKeys) parts = parts.concat(uptime.hashKeys());

    // **The telemetry page's own state** ⇒ ⇒ — the service, the severities,
    // the text and the metric ⇒ ⇒ ⇒.
    if (state.view === 'otel') {
      if (state.otelView && state.otelView !== '*') {
        parts.push('sel=' + encodeURIComponent(state.otelView));
      }
      if (state.otelSeverities && state.otelSeverities.length) {
        parts.push('sev=' + state.otelSeverities.join(','));
      }
      if (state.otelSearch) parts.push('q=' + encodeURIComponent(state.otelSearch));
      if (state.otelFilter) parts.push('filter=' + encodeURIComponent(state.otelFilter));
      if (state.otelFullText) parts.push('ft=' + encodeURIComponent(state.otelFullText));
      if (state.otelFacet && state.otelFacet.attribute) {
        parts.push('attr=' + encodeURIComponent(state.otelFacet.attribute));
      }
      if (state.otelFacetSearch) parts.push('attrs=' + encodeURIComponent(state.otelFacetSearch));
      if (state.otelDenoise) parts.push('denoise=1');
      if (state.otelGroupBy) parts.push('group=' + encodeURIComponent(state.otelGroupBy));
      if (state.otelTimezone && state.otelTimezone !== 'utc') {
        parts.push('zone=' + encodeURIComponent(state.otelTimezone));
      }
      if (state.otelColumns && !state.otelColumns.time) parts.push('notime=1');
      if (state.otelColumns && !state.otelColumns.service) parts.push('nosvc=1');
      // **The window the reader chose** ⇒ ⇒ — a bucket they clicked ⇒ ⇒ —
      // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      if (state.otel.window && state.otel.windowRange === null) {
        parts.push('window=' + state.otel.window.start + ',' + state.otel.window.end);
      }
      if (state.otelTrace) parts.push('trace=' + encodeURIComponent(state.otelTrace));
      if (state.otelMetric) parts.push('metric=' + encodeURIComponent(state.otelMetric));
      if (state.otelPanel === 'metrics') parts.push('panel=metrics');
    }

    FILTER_DEFS.forEach(function (def) {
      var value = state.filters[def.key];
      if (value) parts.push('f=' + encodeURIComponent(def.key + ':' + value));
    });

    var hash = parts.length ? '#' + parts.join('&') : '';
    if (hash !== window.location.hash) {
      window.history.replaceState(null, '', window.location.pathname + window.location.search + hash);
    }
  }

  /**
   * A new token, if the old one can be refreshed.
   * @returns {Promise<string|null>}
   */
  function refreshToken() {
    return request('/api/auth/refresh', { method: 'POST', auth: false, _retried: true })
      .then(function (result) {
        return result && result.token ? result.token : null;
      })
      .catch(function () {
        return null;
      });
  }

  // --- branding ------------------------------------------------------------

  /**
   * The Sumimi paw logo.
   *
   * The geometry is defined once, in `docs/assets/logo.svg`; the documentation site and
   * this dashboard must show the same paw. A test (sumimi/tests/logo.rs) checks that
   * every copy in the repository still matches the canonical file.
   */
  /**
   * The mark: **a paw with the family in it.**
   *
   * **The pad is the big orange cat** ⇒ ⇒ ⇒ (the biggest shape of the print
   * ⇒ ⇒ ⇒, and the brand's colour ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — **and the four toes are
   * the three cats and the owner** ⇒ ⇒ ⇒ (orange, grey, white and blue ⇒
   * ⇒ ⇒) ⇒ ⇒ ⇒.
   */
  var LOGO_SVG = '<svg class="logo" viewBox="0 0 32 32" role="img" aria-label="Sumimi"><g class="paw" fill="currentColor"><ellipse class="paw-toe paw-toe-1" cx="7.4" cy="13.2" rx="2.9" ry="3.9" transform="rotate(-20 7.4 13.2)"/><ellipse class="paw-toe paw-toe-2" cx="12.8" cy="8.8" rx="2.8" ry="3.9" transform="rotate(-7 12.8 8.8)"/><ellipse class="paw-toe paw-toe-3" cx="19.2" cy="8.8" rx="2.8" ry="3.9" transform="rotate(7 19.2 8.8)"/><ellipse class="paw-toe paw-toe-4" cx="24.6" cy="13.2" rx="2.9" ry="3.9" transform="rotate(20 24.6 13.2)"/><path class="paw-pad" d="M9.3 21.2c0-2.8 3-5 6.7-5s6.7 2.2 6.7 5c0 2.5-2.1 4.2-4.4 4.2-.9 0-1.6-.3-2.3-.3s-1.4.3-2.3.3c-2.3 0-4.4-1.7-4.4-4.2z"/></g></svg>';

  /** Where the dashboard's own files live (the map is one of them). */
  var APP_BASE = (function () {
    var script = document.currentScript;
    if (!script || !script.src) return '';
    return script.src.replace(/[^/]*$/, '');
  })();

  /** @returns {SVGElement} */
  function pawLogo() {
    var holder = document.createElement('span');
    holder.innerHTML = LOGO_SVG;
    return holder.firstChild;
  }

  /**
   * One of the icons.
   *
   * **The icons are drawn once, by hand** ⇒ ⇒ ⇒ (the geometry is
   * x-cmd/iconbase's ⇒ ⇒ ⇒ and the colours were rewritten for our surfaces
   * ⇒ ⇒ ⇒) ⇒ ⇒ **and they are the size a person reads at a glance** ⇒ ⇒
   * ⇒ (an icon that is a hairline is a smudge ⇒ ⇒ ⇒).
   *
   * @param {string} name
   * @param {string} [className]
   * @returns {HTMLElement}
   */
  function icon(name, className) {
    var holder = el('span', { class: 'icon' + (className ? ' ' + className : '') });
    var set = window.SUMIMI_ICONS || {};
    var picture = set[name];
    if (!picture) return holder;
    if (typeof picture === 'string') picture = { viewBox: '0 0 24 24', body: picture };
    holder.innerHTML = '<svg viewBox="' + picture.viewBox + '" aria-hidden="true">' + picture.body + '</svg>';
    return holder;
  }

  /**
   * The flag of a country, from its ISO code — two letters, two symbols.
   *
   * **On a system without the flag glyphs it falls back to the letters** ⇒ ⇒
   * ⇒ (Windows has no flag glyphs ⇒ ⇒ ⇒ — the letters still read as the
   * country ⇒ ⇒ ⇒, which is why this is better than a picture of nothing).
   *
   * @param {string} code
   * @returns {string}
   */
  function flagOf(code) {
    var text = String(code || '').toUpperCase();
    if (text.length !== 2) return '';
    var out = '';
    for (var i = 0; i < 2; i++) {
      var code = text.charCodeAt(i);
      if (code < 65 || code > 90) return '';
      out += String.fromCodePoint(0x1F1E6 + (code - 65));
    }
    return out;
  }

  /**
   * The emoji of a device.
   * @param {string} kind  'mobile' | 'tablet' | 'laptop' | 'desktop'
   * @returns {string}
   */
  function deviceOf(kind) {
    if (kind === 'mobile') return '\u{1F4F1}';
    // **A tablet has no emoji of its own** ⇒ ⇒ ⇒ (the phone's it is ⇒ ⇒ ⇒ —
    // the row's name says which one it is anyhow ⇒ ⇒ ⇒).
    if (kind === 'tablet') return '\u{1F4F1}';
    if (kind === 'laptop') return '\u{1F4BB}';
    if (kind === 'desktop') return '\u{1F5A5}';
    return '';
  }

  /**
   * The class of a screen, from its resolution.
   * @param {string} resolution
   * @returns {string}  'mobile' | 'tablet' | 'desktop' | ''
   */
  function screenClass(resolution) {
    var parts = String(resolution || '').split('x');
    var width = parseInt(parts[0], 10) || 0;
    var height = parseInt(parts[1], 10) || 0;
    var short = Math.min(width, height);
    if (!short) return '';
    if (short <= 480) return 'mobile';
    if (short <= 800) return 'tablet';
    return 'desktop';
  }

  /**
   * A binary answer — **the logo of a site.**
   *
   * The API is authenticated with a header ⇒ ⇒ ⇒, and an `<img>` cannot carry
   * one ⇒ ⇒ ⇒ — so the logo is fetched here and handed to the image as an
   * object URL ⇒ ⇒ ⇒.
   * @param {string} path
   * @returns {Promise<string|null>}
   */
  function requestBlob(path) {
    var headers = { Accept: 'image/*' };
    if (state.token) headers.Authorization = 'Bearer ' + state.token;
    return fetch(API_URL + path, {
      headers: headers,
      credentials: 'omit',
      mode: 'cors'
    }).then(function (response) {
      if (!response.ok) return null;
      return response.blob();
    }).then(function (blob) {
      if (!blob || !blob.size) return null;
      return URL.createObjectURL(blob);
    }).catch(function () {
      return null;
    });
  }

  /**
   * The mark of a website: **its own logo**, or the globe when it has none.
   *
   * **The instance fetches the logo** ⇒ ⇒ ⇒ — the reader's browser never
   * asks the tracked site for anything ⇒ ⇒ ⇒ — and a site that has no icon
   * keeps the globe ⇒ ⇒ ⇒.
   * @param {object} website
   * @returns {HTMLElement}
   */
  function siteMark(website) {
    var box = el('span', { class: 'site-mark' }, [icon('globe', 'icon-sm')]);
    if (!website || !website.id) return box;

    requestBlob('/api/websites/' + encodeURIComponent(website.id) + '/favicon').then(function (url) {
      if (!url) return;
      var image = el('img', { class: 'site-logo', src: url, alt: '' });
      image.addEventListener('error', function () {
        box.innerHTML = '';
        box.appendChild(icon('globe', 'icon-sm'));
      });
      box.innerHTML = '';
      box.appendChild(image);
    });
    return box;
  }

  /** The browser's icon, by the name the data holds. */
  var BROWSER_ICONS = {
    chrome: 'browser-chrome',
    chromium: 'browser-chrome',
    'chromium-webview': 'browser-chrome',
    crios: 'browser-chrome',
    firefox: 'browser-firefox',
    fxios: 'browser-firefox',
    safari: 'browser-safari',
    ios: 'browser-safari',
    'ios-webview': 'browser-safari',
    edge: 'browser-edge',
    'edge-chromium': 'browser-edge',
    'edge-ios': 'browser-edge',
    opera: 'browser-opera',
    'opera-mini': 'browser-opera',
    brave: 'browser-brave',
    vivaldi: 'browser-vivaldi'
  };

  /**
   * The operating system's icon, by the name the data holds.
   * @param {string} name
   * @returns {string}
   */
  function osIcon(name) {
    var text = String(name || '').toLowerCase();
    if (text.indexOf('windows') === 0) return 'os-windows';
    if (text.indexOf('android') === 0) return 'os-android';
    if (text === 'ios' || text.indexOf('iphone') === 0 || text.indexOf('ipad') === 0) return 'os-ios';
    if (text.indexOf('mac') === 0 || text.indexOf('os x') === 0) return 'os-macos';
    if (text.indexOf('linux') === 0) return 'os-linux';
    return 'os-generic';
  }

  /**
   * The region a language is spoken in.
   *
   * The tag carries the region when it has one (`en-GB`) ⇒ ⇒; when it does
   * not (`ja`) the language's own region is used ⇒ ⇒.
   */
  var LANGUAGE_REGIONS = {
    en: 'GB', zh: 'CN', ja: 'JP', ko: 'KR', es: 'ES', fr: 'FR', de: 'DE',
    ru: 'RU', ar: 'EG', hi: 'IN', pt: 'BR', it: 'IT', id: 'ID', km: 'KH',
    th: 'TH', tr: 'TR', nl: 'NL', pl: 'PL', sv: 'SE', da: 'DK', fi: 'FI',
    cs: 'CZ', el: 'GR', he: 'IL', hu: 'HU', ro: 'RO', uk: 'UA', vi: 'VN',
    bn: 'BD', fa: 'IR', ta: 'IN', te: 'IN', ml: 'IN', mr: 'IN', gu: 'IN',
    pa: 'IN', ur: 'PK', sw: 'KE', af: 'ZA', ne: 'NP', si: 'LK', my: 'MM',
    bg: 'BG', hr: 'HR', sk: 'SK', sl: 'SI', sr: 'RS', lt: 'LT', lv: 'LV',
    et: 'EE', is: 'IS', ga: 'IE', ms: 'MY', tl: 'PH', fil: 'PH', ca: 'ES',
    eu: 'ES', gl: 'ES', ka: 'GE', hy: 'AM', az: 'AZ', kk: 'KZ', uz: 'UZ',
    be: 'BY', mk: 'MK', sq: 'AL', bs: 'BA', mt: 'MT', fo: 'FO'
  };

  /**
   * The emoji of the region a language belongs to.
   * @param {string} tag  'en-US', 'ja', 'unknown'
   * @returns {string}
   */
  function languageFlag(tag) {
    var text = String(tag || '').trim();
    if (!text || text === 'unknown') return '';
    var parts = text.split(/[-_]/);
    var region = '';
    // **The last piece is the region** ⇒ ⇒ — but only when it is one ⇒ ⇒
    // (a script is not ⇒ ⇒, and neither is the number Latin America has ⇒ ⇒).
    if (parts.length > 1 && /^[A-Za-z]{2}$/.test(parts[parts.length - 1])) {
      region = parts[parts.length - 1];
    }
    if (!region) region = LANGUAGE_REGIONS[parts[0].toLowerCase()] || '';
    return flagOf(region);
  }

  // --- the loading bar -----------------------------------------------------

  /** Show that something is loading. */
  function startLoading() {
    if (!loadBar) {
      loadBar = el('div', { class: 'loadbar', style: 'width: 30%' });
      document.body.appendChild(loadBar);
    }
    loadBar.classList.remove('is-idle');
    loadBar.style.width = '70%';
  }

  /** Nothing is loading any more. */
  function stopLoading() {
    if (!loadBar) return;
    loadBar.style.width = '100%';
    loadBar.classList.add('is-idle');
  }

  // --- views ---------------------------------------------------------------

  /** A short, human-readable error message. Never a stack trace. */
  function errorMessage(error) {
    if (error instanceof ApiError) return error.message;
    if (error && typeof error.message === 'string' && error.message) return error.message;
    return t('shell.somethingWrong');
  }

  /**
   * Render the login screen.
   * @param {string} [message]  an error to show
   */
  function renderLogin(message) {
    clear(root);

    var username = el('input', {
      type: 'text',
      id: 'sumimi-username',
      name: 'username',
      autocomplete: 'username',
      autocapitalize: 'off',
      spellcheck: 'false',
      required: true,
      class: 'field-input'
    });

    var password = el('input', {
      type: 'password',
      id: 'sumimi-password',
      name: 'password',
      autocomplete: 'current-password',
      required: true,
      class: 'field-input'
    });

    var error = el('p', { class: 'form-error', role: 'alert', id: 'sumimi-login-error' });
    if (message) error.textContent = message;

    var submit = el('button', { type: 'submit', class: 'btn btn-primary' }, [t('login.signin')]);

    var form = el(
      'form',
      {
        class: 'login-form',
        novalidate: false,
        onsubmit: function (event) {
          event.preventDefault();
          login(username.value.trim(), password.value, error, submit);
        }
      },
      [
        error,
        el('div', { class: 'field' }, [
          el('label', { for: 'sumimi-username', text: t('login.username') }),
          username
        ]),
        el('div', { class: 'field' }, [
          el('label', { for: 'sumimi-password', text: t('login.password') }),
          password
        ]),
        submit
      ]
    );

    var card = el('div', { class: 'login-card' }, [
      el('div', { class: 'brand brand-login' }, [pawLogo(),
        el('span', { class: 'brand-name', text: 'Sumimi' })
      ]),
      el('p', { class: 'brand-slogan', text: t('login.slogan') }),
      form
    ]);

    root.appendChild(el('div', { class: 'login-wrap' }, [card]));

    username.focus();
  }

  /**
   * Try to sign in.
   * @param {string} username
   * @param {string} password
   * @param {HTMLElement} errorBox
   * @param {HTMLElement} submit
   */
  function login(username, password, errorBox, submit) {
    if (!username || !password) {
      errorBox.textContent = t('login.needBoth');
      return;
    }

    errorBox.textContent = '';
    submit.disabled = true;
    submit.textContent = t('login.signingIn');

    request('/api/login', {
      method: 'POST',
      auth: false,
      body: { username: username, password: password }
    })
      .then(function (result) {
        if (!result || !result.token) throw new ApiError(t('shell.noToken'), 0);
        state.token = result.token;
        state.user = result.user || null;
        writeToken(state.token);
        start();
      })
      .catch(function (error) {
        submit.disabled = false;
        submit.textContent = t('login.signin');
        errorBox.textContent = errorMessage(error);
        password.focus();
      });
  }

  // --- the shell -----------------------------------------------------------

  /**
   * The range picker — the presets and the custom window.
   *
   * Every instance shows the window in force and changes it, so the wall's
   * picker and a site's picker are the same control in two places.
   */
  function rangePicker() {
    // **One button, and the windows are inside it** ⇒ ⇒ ⇒ (ten buttons in a
    // row is a strip that pushes the custom window onto the next line ⇒ ⇒ ⇒
    // and says nothing about which window is in force ⇒ ⇒ ⇒).
    var menu = el('details', { class: 'range-menu' }, [
      el('summary', { class: 'range-current', title: rangeLabel() }, [
        // **The button says which window is in force** ⇒ ⇒ ⇒ (it is written
        // when the button is made ⇒ ⇒ ⇒ — the sync runs before the buttons
        // exist ⇒ ⇒ ⇒, and a control that starts empty stays empty).
        el('span', { class: 'range-current-label', text: windowName() }),
        el('span', { class: 'range-caret', text: '\u25be' })
      ]),
      el('div', { class: 'range-menu-box' }, [
        el('div', { class: 'range-menu-list', role: 'group', 'aria-label': t('shell.range') },
          RANGES.map(function (range) {
            return el('button', {
              type: 'button',
              // **The window in force is marked in the menu too** ⇒ ⇒ ⇒
              // (the mark is painted when the item is made ⇒ ⇒ ⇒ — the sync
              // runs before the menu exists ⇒ ⇒ ⇒).
              class: 'range-item' + (range.id === state.range ? ' is-active' : ''),
              'data-range': range.id,
              text: rangeName(range.id),
              'aria-pressed': range.id === state.range ? 'true' : 'false',
              onclick: function () {
                if (state.range === range.id) return;
                state.range = range.id;
                state.custom = null;
                // **A new length starts at the present** ⇒ ⇒ (the window that
                // was two months back is not the window two months back of
                // another length ⇒ ⇒).
                state.offset = 0;
                menu.removeAttribute('open');
                syncRangeButtons();
                noteState('the window changed');
                saveView(currentView());
                writeHashState();
                reloadEverything();
              }
            });
          })
        )
      ])
    ]);

    // The custom window: two dates, and the range they make.
    var fromInput = el('input', { type: 'date', class: 'field-input' });
    var toInput = el('input', { type: 'date', class: 'field-input' });

    // The dates start on the last thirty days — the window the wall shows by
    // default — so the picker opens on something sensible.
    var today = new Date();
    var monthAgo = new Date(today.getTime() - 30 * 24 * 60 * 60 * 1000);
    fromInput.value = dateInput(monthAgo);
    toInput.value = dateInput(today);

    var customRange = el('details', { class: 'range-custom' }, [
      el('summary', { text: t('shell.custom') }),
      el('div', { class: 'range-form' }, [
        el('label', { text: t('shell.from') }, [fromInput]),
        el('label', { text: t('shell.to') }, [toInput]),
        el('p', { class: 'range-hint', text: t('shell.lastDay') }),
        el('button', {
          type: 'button',
          class: 'btn btn-primary',
          onclick: function () {
            var from = Date.parse(fromInput.value + 'T00:00:00');
            var to = Date.parse(toInput.value + 'T00:00:00');
            if (isNaN(from) || isNaN(to)) {
              customRange.removeAttribute('open');
              return;
            }
            // The end is exclusive: the day after the last one.
            state.custom = { start: from, end: to + 24 * 60 * 60 * 1000 };
            state.range = 'custom';
            state.offset = 0;
            customRange.removeAttribute('open');
            menu.removeAttribute('open');
            syncRangeButtons();
            noteState('the window changed');
            saveView(currentView());
            writeHashState();
            reloadEverything();
          }
        }, [t('shell.apply')])
      ])
    ]);

    // **The custom window is part of the menu** ⇒ ⇒ ⇒ (it was the tenth
    // button of the strip ⇒ ⇒ ⇒ — and the strip was too long for the row ⇒
    // ⇒ ⇒, so the custom window fell onto the next line ⇒ ⇒ ⇒).
    menu.querySelector('.range-menu-box').appendChild(customRange);

    // **The two arrows beside the window** ⇒ ⇒ ⇒ (the reference has them:
    // a dropdown that says which window, and two arrows that move through
    // time ⇒ ⇒ ⇒ — "how do I go back" gets an answer ⇒ ⇒ ⇒).
    //
    // **They are the period before and the period after** ⇒ ⇒ ⇒ (the way the
    // reference uses them ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — not the length of the window ⇒ ⇒
    // ⇒ ⇒: a reader wants last month, not a longer month ⇒ ⇒ ⇒.
    var back = el('button', {
      type: 'button',
      class: 'range-step',
      title: t('shell.previousWindow'),
      'aria-label': t('shell.previousWindow'),
      onclick: function () { stepRange(-1); }
    }, ['\u2039']);

    var forward = el('button', {
      type: 'button',
      class: 'range-step',
      title: t('shell.nextWindow'),
      'aria-label': t('shell.nextWindow'),
      onclick: function () { stepRange(1); }
    }, ['\u203a']);

    // **The arrows follow the window** ⇒ ⇒ ⇒ (they stood on either side of
    // it ⇒ ⇒ ⇒ — and a reader looks for the window first ⇒ ⇒ ⇒, so the
    // arrows belong after it ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    return el('div', { class: 'range-picker' }, [menu, back, forward]);
  }

  /**
   * Move to the period before or the period after.
   *
   * **The window keeps its length and moves in time** ⇒ ⇒ — one period back
   * is the same span of days, one period earlier ⇒ ⇒. The period after is
   * only there while there is still something to see ⇒ ⇒ (the window after
   * the present one is the future ⇒ ⇒).
   * @param {number} direction  -1 for the period before, 1 for the one after
   */
  function stepRange(direction) {
    // **Only a window with a length can move** ⇒ ⇒ — "everything" and a
    // window the reader typed have no length to move ⇒ ⇒.
    if (state.range === 'all' || state.range === 'custom') return;

    var back = Math.max(0, (state.offset || 0) - direction);
    if (back === (state.offset || 0)) return;

    state.offset = back;
    syncRangeButtons();
    noteState('the window moved');
    saveView(currentView());
    writeHashState();
    reloadEverything();
  }

  /**
   * Render the dashboard shell: the top bar and the wall.
   *
   * The top bar carries the things that apply to everything: the marked
   * traffic, the theme and the account. **The window is not one of them** —
   * it belongs to the wall, and to each site.
   */
  function renderShell() {
    clear(root);

    /**
     * One of the navigation's links.
     * @param {string} label
     * @param {string} view  the page it goes to
     * @returns {HTMLElement}
     */
    function navLink(label, view) {
      var on = sideActive(view);
      return el('button', {
        type: 'button',
        class: 'side-link' + (on ? ' is-active' : ''),
        'data-view': view,
        'aria-current': on ? 'page' : null,
        onclick: function () { go(view); }
      }, [
        icon(NAV_ICONS[view] || 'wall'),
        el('span', { text: label })
      ]);
    }

    var refreshButton = el('button', {
      type: 'button',
      class: 'btn btn-icon',
      title: t('shell.refresh'),
      'aria-label': t('shell.refresh'),
      onclick: function () {
        loadWall();
      }
    }, ['↻']);

    var autoButton = el('button', {
      type: 'button',
      class: 'btn btn-sm',
      title: t('shell.auto'),
      onclick: function () {
        state.autoRefresh = !state.autoRefresh;
        syncAutoButton();
        scheduleRefresh();
      }
    }, [t('shell.auto')]);

    function syncAutoButton() {
      autoButton.classList.toggle('is-active', state.autoRefresh);
      autoButton.setAttribute('aria-pressed', state.autoRefresh ? 'true' : 'false');
    }

    var themeButton = el('button', {
      type: 'button',
      // **The two buttons at the foot of the bar look the same** ⇒ ⇒ ⇒ (the
      // theme was a filled box and the way out was not ⇒ ⇒ ⇒ — so one of
      // them looked like it was pressed ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
      class: 'btn btn-icon btn-ghost',
      title: t('shell.theme'),
      'aria-label': t('shell.theme'),
      onclick: function () {
        var next = readTheme() === 'dark' ? 'light' : 'dark';
        writeTheme(next);
        applyTheme(next);
        syncThemeButton();
      }
    });

    /** The theme button says which theme it switches to. */
    function syncThemeButton() {
      var theme = readTheme();
      themeButton.textContent = theme === 'dark' ? '☾' : '☀';
      themeButton.title = theme === 'dark' ? 'The theme: dark — click for light' : 'The theme: light — click for dark';
    }

    var logout = el('button', {
      type: 'button',
      class: 'btn btn-icon btn-ghost',
      title: t('shell.logout'),
      'aria-label': t('shell.logout'),
      onclick: function () {
        clearToken();
        state.token = null;
        state.user = null;
        state.websites = [];
        state.openSiteId = null;
        writeHashState();
        renderLogin('');
      }
    }, ['\u21aa']);

    // **The wall's own node** ⇒ ⇒ ⇒ it survives the shell being rebuilt
    // (which happens when the websites arrive ⇒ ⇒ ⇒ and the bar on the left
    // has to learn about them ✓).
    if (!wallRoot) wallRoot = el('div', { class: 'wall' });

    // **The top bar is small on purpose** ⇒ ⇒ ⇒ (the bar on the left holds
    // the navigation and the websites ⇒ ⇒ ⇒ and this one holds only what
    // belongs to every page ⇒ ⇒ ⇒).
    var toggle = el('button', {
      type: 'button',
      class: 'btn btn-icon side-toggle',
      title: state.sideOff ? t('shell.showBar') : t('shell.hideBar'),
      'aria-label': state.sideOff ? t('shell.showBar') : t('shell.hideBar'),
      onclick: function () {
        state.sideOff = !state.sideOff;
        writeSide();
        renderShell();
      }
    }, ['\u2630']);

    // **The top bar carries the name of the page and the button that folds
    // the bar on the left** ⇒ ⇒ ⇒ (the theme and the account are in the
    // foot of that bar ⇒ ⇒ ⇒ — the bar collects the instance ⇒ ⇒ ⇒, so the
    // account belongs there too ⇒ ⇒ ⇒).
    // **The name of the product is in the bar** ⇒ ⇒ ⇒ (it was at the top of
    // the bar on the left ⇒ ⇒ ⇒ — a row of the sidebar's for a name and a
    // mark ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — so the sidebar starts with the navigation ⇒ ⇒ ⇒.
    var brand = el('span', { class: 'brand topbar-brand' }, [
      pawLogo(),
      el('span', { class: 'brand-name', text: 'Sumimi' })
    ]);

    var header = el('header', { class: 'topbar' }, [
      toggle,
      brand,
      el('div', { class: 'topbar-lead', id: 'sumimi-topbar-lead' }),
      // **The name and what belongs to it stand together** ⇒ ⇒ ⇒ (the
      // website's settings sat at the far end of the bar ⇒ ⇒ ⇒ — a long way
      // from the name of the thing they belong to ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
      el('div', { class: 'topbar-name' }, [
        el('h1', { class: 'topbar-title', text: pageTitle() }),
        el('span', { class: 'topbar-actions', id: 'sumimi-topbar-actions' })
      ]),
      el('div', { class: 'topbar-tools', id: 'sumimi-topbar-tools' })
    ]);

    // **The bar on the left** — the navigation and the websites ⇒ ⇒ ⇒ it
    // is the thing that *collects* the instance ⇒ ⇒ ⇒ (and it folds away, so
    // the wall can take the whole window ⇒ ⇒ ⇒).
    // **The language** — a small switcher at the foot of the bar.
    var languageSelect = el('select', {
      class: 'select side-lang',
      title: t('shell.language'),
      'aria-label': t('shell.language'),
      onchange: function () {
        language = languageSelect.value;
        writeLanguage(language);
        renderShell();
        renderCurrent();
      }
    }, LANGUAGES.map(function (item) {
      // **The flag of the region the language comes from** ⇒ ⇒ ⇒ (a person
      // reads the flag before the word ⇒ ⇒ ⇒ — and the four languages are
      // four countries ⇒ ⇒ ⇒).
      return el('option', { value: item.id, text: flagOf(item.flag) + ' ' + item.label });
    }));
    languageSelect.value = language;

    // **The websites are in the order of the wall** ⇒ ⇒ ⇒ (the bar on the
    // left is where the instance is collected ⇒ ⇒ ⇒ — so the list and the
    // wall say the same thing ⇒ ⇒ ⇒).
    var sideSites = orderedWebsites().map(function (website, index) {
      return el('button', {
        type: 'button',
        class: 'side-site' + (state.openSiteId === website.id ? ' is-active' : ''),
        'data-site': website.id,
        title: website.domain || website.name,
        onclick: function () { openSite(website.id); }
      }, [
        // **The order is here** ⇒ ⇒ ⇒ (the panels on the wall are in this
        // order ⇒ ⇒ ⇒ — and the bar on the left is where the order is set
        // ⇒ ⇒ ⇒, so the number belongs here ⇒ ⇒ ⇒).
        el('span', { class: 'side-site-index', text: String(index + 1).padStart(2, '0') }),
        // **The mark is the site's own logo** ⇒ ⇒ ⇒ (the globe is what it is
        // when the site has none ⇒ ⇒ ⇒ — a letter in a box reads as a delete
        // button ⇒ ⇒ ⇒).
        el('span', { class: 'side-site-mark' }, [siteMark(website)]),
        el('span', { class: 'side-site-text' }, [
          el('span', { class: 'side-site-name', text: website.name || website.domain || website.id }),
          el('span', { class: 'side-site-domain', text: website.domain || '' })
        ])
      ]);
    });

    // **The uptime has its own bar on the left** — it is a page of its own,
    // and it is not about the websites: no website list, and none of the
    // pages that belong to the website world.
    var uptimeSideLists = [
      el('div', { class: 'side-list' }, [
        navLink(t('uptime.title'), 'uptime'),
        // **The status page** — the outside's answer, and it opens in its
        // own window because it is a page of its own.
        el('a', {
          class: 'side-link',
          href: '/status',
          target: '_blank',
          rel: 'noreferrer',
          title: t('uptime.statusPageHint')
        }, [icon('wall'), el('span', { text: t('uptime.statusPage') })]),
        // **The maintenance windows have their own page.**
        el('a', {
          class: 'side-link',
          href: '/uptime/maintenance',
          title: t('uptime.maintenanceTitle')
        }, [el('span', { text: t('uptime.maintenanceTitle') })])
      ]),
      // **The way to add one** — its own place above the list (Kuma has it
      // there), because the form it opens is five fields wide and the bar
      // on the left is not. **Not on the windows' page** — that page is
      // about windows, and a monitor is not a window.
      /\/uptime\/maintenance\/?$/.test(window.location.pathname || '') ? null : el('div', {
        class: 'side-list side-uptime-add'
      }, [uptime.sideAdd ? uptime.sideAdd() : null]),
      // **The views** — the global first, then the summaries. They are in
      // the bar on the left (the same bar the navigation is in), so the page
      // has one column on the left and not two.
      el('div', { class: 'side-list side-sites' }, [
        el('p', { class: 'side-title' }, [
          el('span', { text: t('uptime.views') })
        ]),
        el('div', { class: 'uptime-views', id: 'sumimi-uptime-views' })
      ])
    ];

    var websiteSideLists = [
      el('div', { class: 'side-list' }, [
        navLink(t('shell.wall'), 'wall'),
        navLink(t('uptime.title'), 'uptime'),
        navLink(t('otel.title'), 'otel'),
        navLink(t('org.title'), 'org'),
        navLink(t('shell.health'), 'status'),
        navLink(t('shell.settings'), 'settings'),
        // **The instance's settings are the instance's** ⇒ ⇒ ⇒ (they are
        // what every website inherits ⇒ ⇒ ⇒ — so they are not the
        // overview's own settings ⇒ ⇒ ⇒, and they stand on their own in
        // the list ⇒ ⇒ ⇒) ⇒ ⇒ ⇒. **A website's settings are its own**
        // ⇒ ⇒ ⇒ (they stand by the website's name ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
        // **The debug mode is a switch, and a switch is not a page** ⇒ ⇒
        // (it was in this list ⇒ ⇒ — and it was marked as the page you are
        // on ⇒ ⇒ — so the bar said "you are here" on every screen ⇒ ⇒)
        // ⇒ ⇒. **It lives on the settings page** ⇒ ⇒.
      ]),
      el('div', { class: 'side-list side-sites' }, [
        el('p', { class: 'side-title' }, [
          el('span', { text: t('shell.websites') }),
          el('span', { class: 'side-count', text: String(state.websites.length) })
        ])
      ].concat(sideSites))
    ];

    var side = el('aside', { class: 'side' }, [
      el('div', { class: 'side-scroll' }, state.view === 'uptime' ? uptimeSideLists : websiteSideLists),
      el('div', { class: 'side-foot' }, [
        // **The report button** ⇒ ⇒ — it is there only when something went
        // wrong ⇒ ⇒, and it disappears once it has been used ⇒ ⇒.
        el('button', {
          type: 'button',
          class: 'side-report',
          id: 'sumimi-report',
          style: state.report ? '' : 'display:none',
          onclick: function () {
            var text = reportText();
            if (navigator.clipboard && navigator.clipboard.writeText) {
              navigator.clipboard.writeText(text).catch(function () {});
            }
            state.report = null;
            this.style.display = 'none';
            this.textContent = t('shell.reportCopied');
          }
        }, [t('shell.report')]),
        el('div', { class: 'side-account' }, [
          el('span', {
            class: 'side-account-mark',
            text: (state.user && state.user.username ? state.user.username : '?').charAt(0).toUpperCase()
          }),
          el('span', { class: 'side-account-name', text: state.user && state.user.username ? state.user.username : '' }),
          el('span', { class: 'side-account-gap' }),
          themeButton,
          logout
        ]),
        languageSelect,
        // **Which instance is answering** ⇒ ⇒ ⇒ (the dashboard can read from
        // another one ⇒ ⇒ ⇒ — "?api=" says so on the address bar and nowhere
        // else ⇒ ⇒ ⇒ — so the bar says it too ⇒ ⇒ ⇒).
        el('p', { class: 'side-instance', text: window.location.host })
      ])
    ]);

    // **A scrim under the bar** ⇒ ⇒ ⇒ (on a phone the bar is over the
    // content ⇒ ⇒ ⇒ and tapping outside it closes it ⇒ ⇒ ⇒ — otherwise the
    // bar is a trap you can only leave by picking something ✓ ⇒ ⇒ ⇒).
    var scrim = el('div', {
      class: 'side-scrim',
      onclick: function () {
        state.sideOff = true;
        writeSide();
        renderShell();
      }
    });

    // **The uptime's bar is wider** — the list of monitors lives there, and
    // a name cut in half is a name that cannot be read.
    var shellClass = 'app-shell'
      + (state.tv ? ' is-tv' : '')
      + (state.view === 'uptime' ? ' is-uptime' : '');

    root.appendChild(el('div', { class: shellClass }, [
      header,
      el('div', { class: 'shell' + (state.sideOff ? ' side-off' : '') }, [
        side,
        scrim,
        el('div', { class: 'content' }, [wallRoot])
      ])
    ]));

    root._sumimi = { themeButton: themeButton };
    syncRangeButtons();
    syncMarkerBoxes();
    syncMarkedCount();
    syncAutoButton();
    syncThemeButton();
  }

  /** Say which window is in force — on the button and in the menu. */
  function syncRangeButtons() {
    var label = document.querySelector('.range-current-label');
    if (label) label.textContent = windowName();

    Array.prototype.forEach.call(document.querySelectorAll('.range-item'), function (button) {
      var active = button.getAttribute('data-range') === state.range;
      button.setAttribute('aria-pressed', active ? 'true' : 'false');
      button.classList.toggle('is-active', active);
    });

    // **The arrows say what they can do** ⇒ ⇒ (the one towards the future
    // is dark when the future has nothing in it ⇒ ⇒ — and both are dark when
    // the window has no length to move ⇒ ⇒).
    var movable = state.range !== 'all' && state.range !== 'custom';
    var steps = document.querySelectorAll('.range-step');
    if (steps.length >= 2) {
      steps[0].disabled = !movable;
      steps[1].disabled = !movable || !(state.offset > 0);
    }
  }

  /** Show how many kinds of marked traffic are counted anyway. */
  function syncMarkedCount() {
    var counter = document.getElementById('sumimi-marked-count');
    if (!counter) return;
    counter.textContent = state.markers.length ? String(state.markers.length) : '';
  }

  // --- the order -------------------------------------------------------------

  /**
   * The form that adds a website.
   *
   * **The empty state says to add one ⇒ ⇒ ⇒ so the button is right there** ⇒
   * ⇒ ⇒ (telling somebody to go and do it somewhere else is the same as not
   * having it ✓ ⇒ ⇒ ⇒).
   */
  function newWebsiteForm() {
    var nameInput = el('input', { type: 'text', class: 'field-input', placeholder: t('config.namePlaceholder') });
    var domainInput = el('input', { type: 'text', class: 'field-input', placeholder: 'example.com' });
    var note = el('p', { class: 'empty-hint' });

    var add = el('button', {
      type: 'button',
      class: 'btn btn-primary',
      onclick: function () {
        var name = nameInput.value.trim();
        if (!name) {
          note.textContent = t('wall.needName');
          return;
        }
        add.disabled = true;
        note.textContent = t('wall.adding');
        request('/api/websites', {
          method: 'POST',
          body: { name: name, domain: domainInput.value.trim() || null }
        }).then(function () {
          loadWall();
        }).catch(function (error) {
          add.disabled = false;
          note.textContent = errorMessage(error);
        });
      }
    }, [t('wall.add')]);

    return el('div', { class: 'new-site' }, [
      el('div', { class: 'new-site-fields' }, [nameInput, domainInput]),
      add,
      note
    ]);
  }

  /**
   * The websites in the order the wall shows them.
   *
   * **The order is the instance's**, not this browser's ⇒ ⇒ the wall looks
   * the same on the television and on the laptop. A website the order does
   * not mention keeps the place it had.
   */
  function orderedWebsites() {
    var order = state.order || [];
    var at = function (id) {
      var index = order.indexOf(id);
      return index === -1 ? order.length + 1 : index;
    };
    return state.websites.slice().sort(function (a, b) {
      return at(a.id) - at(b.id);
    });
  }

  /** Move one website before or after another one, and remember it. */
  function moveWebsite(fromId, toId, after) {
    var order = orderedWebsites().map(function (website) { return website.id; });
    var from = order.indexOf(fromId);
    if (from === -1) return;
    order.splice(from, 1);

    var to = order.indexOf(toId);
    if (to === -1) to = order.length - 1;
    order.splice(after ? to + 1 : to, 0, fromId);

    state.order = order;
    saveDashboardSettings();
    renderWall();
  }

  /** Keep the dashboard's settings on the instance. */
  function saveDashboardSettings() {
    request('/api/dashboard', { method: 'PUT', body: { order: state.order } })
      .catch(function () {
        /* the order is a convenience: not being able to keep it is no crash */
      });
  }

  /**
   * Put the page's name in the top bar.
   *
   * **The bar's title follows the page** ⇒ ⇒ ⇒ (it is one line that says
   * where you are ⇒ ⇒ ⇒ and it must not go stale when the page changes ⇒
   * ⇒ ⇒).
   */
  function syncTitle() {
    var title = document.querySelector('.topbar-title');
    if (title) title.textContent = pageTitle();
  }

  /**
   * Put a view's head into the top bar.
   *
   * **The top bar is the header** ⇒ ⇒ (one row, not two ⇒ ⇒ — the row that
   * carried nothing but a fold button and a name is gone ⇒ ⇒) ⇒ ⇒.
   *
   * @param {object} parts  `{ lead, tools }` — what the view puts in the bar
   */
  function setHeader(parts) {
    var lead = document.getElementById('sumimi-topbar-lead');
    var actions = document.getElementById('sumimi-topbar-actions');
    var tools = document.getElementById('sumimi-topbar-tools');
    if (lead) {
      clear(lead);
      if (parts && parts.lead) lead.appendChild(parts.lead);
    }
    if (actions) {
      clear(actions);
      if (parts && parts.actions) actions.appendChild(parts.actions);
    }
    if (tools) {
      clear(tools);
      if (parts && parts.tools) tools.appendChild(parts.tools);
    }
  }

  /**
   * The name of the page on screen — the top bar's title.
   * @returns {string}
   */
  function pageTitle() {
    if (state.tv) {
      var website = findWebsite(state.openSiteId);
      return website ? (website.name || website.domain || website.id) : t('shell.tvTitleName');
    }
    if (state.view === 'uptime') {
      // **The windows have their own page** — and their own name.
      if (/\/uptime\/maintenance\/?$/.test(window.location.pathname || '')) {
        return t('uptime.maintenanceTitle');
      }
      return t('uptime.title');
    }
    if (state.view === 'otel') return t('otel.title');
    if (state.view === 'status') return t('shell.health');
    if (state.view === 'org') {
      var org = orgById(state.orgId);
      return org ? org.name : t('org.title');
    }
    if (state.view === 'settings') {
      var site = findWebsite(state.openSiteId);
      return site ? (site.name || site.domain || site.id) : t('shell.settings');
    }
    if (state.view === 'site' || state.view === 'sessions' || state.view === 'events') {
      var own = findWebsite(state.openSiteId);
      return own ? (own.name || own.domain || own.id) : t('shell.websites');
    }
    return t('shell.wall');
  }

  /**
   * Render the page that is on screen.
   *
   * **One place decides what is on screen** ⇒ ⇒ ⇒ (the navigation, the
   * address and the rendering cannot disagree ⇒ ⇒ ⇒).
   */
  function renderCurrent() {
    if (state.tv) {
      renderTv();
      return;
    }
    if (state.view === 'uptime') {
      // **The maintenance windows have their own page.**
      if (/\/uptime\/maintenance\/?$/.test(window.location.pathname || '')) {
        uptime.renderUptimeMaintenance();
      } else {
        uptime.renderUptime();
      }
      return;
    }
    if (state.view === 'otel') {
      renderOtel();
      return;
    }
    if (state.view === 'org') {
      renderOrg();
      return;
    }
    if (state.view === 'status') {
      renderStatus();
      return;
    }
    if (state.view === 'settings') {
      if (state.openSiteId) {
        openConfig(state.openSiteId);
      } else {
        openInstance();
      }
      return;
    }
    if (state.view === 'site') {
      renderSite();
      return;
    }
    if (state.view === 'sessions' || state.view === 'events') {
      renderLog(state.view);
      return;
    }
    renderWall();
  }

  /**
   * Go to another page.
   *
   * **Every page has its own address** ⇒ ⇒ ⇒ (the browser's back button
   * works ⇒ ⇒ ⇒ and a link can be shared ⇒ ⇒ ⇒).
   * @param {string} view
   */

  /**
   * **The organizations** — the tenants the account belongs to.
   *
   * The rules are Umami's: the owner and the manager may add or change a
   * member, **the owner is not given away**, and a member may only change
   * somebody of a lower rank than their own. The server keeps the rules; the
   * page only offers what is allowed.
   */
  function openOrg(id) {
    state.view = 'org';
    state.orgId = id || null;
    state.openSiteId = null;
    writeHashState();
    syncTitle();
    syncSide();
    renderOrg();
    loadOrgs();
    // **The bar's websites** — the list on the left is the reader's, and it
    // is the same whoever's page is open.
    request('/api/websites').then(function (websites) {
      state.websites = websites || [];
      renderShell();
    }).catch(function () {});
  }

  /** The org the page is about. */
  function orgById(id) {
    var list = state.orgs || [];
    for (var index = 0; index < list.length; index += 1) {
      if (list[index].id === id) return list[index];
    }
    return null;
  }

  /** The orgs the account belongs to. */
  function loadOrgs() {
    return request('/api/teams').then(function (result) {
      state.orgs = result || [];
      renderOrg();
    }).catch(function () {
      state.orgs = [];
    });
  }

  /** The roles a member can be given — **the owner is not one of them**. */
  var ORG_ROLES = [
    { value: 'team-manager', word: 'org.role.manager' },
    { value: 'team-member', word: 'org.role.member' },
    { value: 'team-view-only', word: 'org.role.view' }
  ];

  /** The name a role has for a reader. */
  function orgRoleName(role) {
    if (role === 'team-owner') return t('org.role.owner');
    if (role === 'team-manager') return t('org.role.manager');
    if (role === 'team-view-only') return t('org.role.view');
    return t('org.role.member');
  }

  /** The page — the list and the way in, or the organization itself. */
  function renderOrg() {
    if (!wallRoot) return;
    clear(wallRoot);
    wallRoot.className = 'wall is-org';

    var body = el('div', { class: 'page-body' });
    wallRoot.appendChild(body);
    var inner = el('div', { class: 'page-body-inner' });
    body.appendChild(inner);

    var org = orgById(state.orgId);
    if (!org) {
      inner.appendChild(el('p', { class: 'wall-sub', text: t('org.theirs') }));
      inner.appendChild(orgJoinForm());
      inner.appendChild(orgCreateForm());
      var list = el('div', { class: 'org-list' });
      inner.appendChild(list);
      paintOrgList(list);
      return;
    }

    inner.appendChild(el('h2', { class: 'card-title' }, [el('span', { text: org.name })]));
    inner.appendChild(orgCodeBox(org));
    inner.appendChild(el('h3', { class: 'card-title' }, [el('span', { text: t('org.members') })]));
    inner.appendChild(orgMemberForm(org));
    var members = el('div', { class: 'org-members' });
    inner.appendChild(members);
    paintOrgMembers(org, members);
    inner.appendChild(el('h3', { class: 'card-title' }, [el('span', { text: t('org.websites') })]));
    var sites = el('div', { class: 'org-sites' });
    inner.appendChild(sites);
    paintOrgSites(org, sites);
    inner.appendChild(orgDeleteButton(org));
  }

  /** The list of the account's organizations. */
  function paintOrgList(holder) {
    clear(holder);
    var list = state.orgs || [];
    if (!list.length) {
      holder.appendChild(el('p', { class: 'empty-hint', text: t('site.noMatch') }));
      return;
    }
    list.forEach(function (org) {
      holder.appendChild(el('button', {
        type: 'button',
        class: 'org-item',
        onclick: function () { openOrg(org.id); }
      }, [
        icon('visitors', 'icon-sm'),
        el('span', { class: 'org-item-name', text: org.name })
      ]));
    });
  }

  /**
   * **The code that opens the organization** — the invitation.
   *
   * Only the owner and the manager see it (the server hides it from the
   * others), and it is what somebody types to join.
   */
  function orgCodeBox(org) {
    var holder = el('div', { class: 'org-code' });
    request('/api/teams/' + encodeURIComponent(org.id)).then(function (team) {
      clear(holder);
      var code = team && team.accessCode;
      if (!code) return;
      holder.appendChild(el('span', { class: 'org-code-label', text: t('org.code') }));
      holder.appendChild(el('code', { class: 'org-code-value', text: code }));
      holder.appendChild(el('span', { class: 'org-code-what', text: t('org.code.what') }));
    }).catch(function () {});
    return holder;
  }

  /** The way in — **the code somebody gave you**. */
  function orgJoinForm() {
    var code = el('input', { type: 'text', class: 'field-input', placeholder: t('org.code') });
    var status = el('p', { class: 'config-status' });
    return el('form', {
      class: 'org-form',
      onsubmit: function (event) {
        event.preventDefault();
        var value = code.value.trim();
        if (!value) return;
        status.textContent = t('config.saving');
        request('/api/teams/join', { method: 'POST', body: { accessCode: value } })
          .then(function (org) {
            status.textContent = t('config.saved');
            code.value = '';
            openOrg(org.id);
          })
          .catch(function (error) {
            status.textContent = errorMessage(error);
          });
      }
    }, [
      el('h3', { class: 'card-title' }, [el('span', { text: t('org.join') })]),
      el('div', { class: 'org-form-row' }, [code, el('button', { type: 'submit', class: 'btn btn-primary', text: t('org.join') })]),
      status
    ]);
  }

  /** The way to make one — **the creator owns it**. */
  function orgCreateForm() {
    var name = el('input', { type: 'text', class: 'field-input', placeholder: t('org.name') });
    var status = el('p', { class: 'config-status' });
    return el('form', {
      class: 'org-form',
      onsubmit: function (event) {
        event.preventDefault();
        var value = name.value.trim();
        if (!value) return;
        status.textContent = t('config.saving');
        request('/api/teams', { method: 'POST', body: { name: value } })
          .then(function (org) {
            status.textContent = t('config.saved');
            name.value = '';
            openOrg(org.id);
          })
          .catch(function (error) {
            status.textContent = errorMessage(error);
          });
      }
    }, [
      el('h3', { class: 'card-title' }, [el('span', { text: t('org.create') })]),
      el('div', { class: 'org-form-row' }, [name, el('button', { type: 'submit', class: 'btn', text: t('org.create') })]),
      status
    ]);
  }

  /** The way to add a member — **the owner and the manager may**. */
  function orgMemberForm(org) {
    var account = el('input', { type: 'text', class: 'field-input', placeholder: t('org.account') });
    var role = el('select', { class: 'select' }, ORG_ROLES.map(function (item) {
      return el('option', { value: item.value, text: t(item.word) });
    }));
    var status = el('p', { class: 'config-status' });
    return el('form', {
      class: 'org-form',
      onsubmit: function (event) {
        event.preventDefault();
        var name = account.value.trim();
        if (!name) return;
        status.textContent = t('config.saving');
        request('/api/teams/' + encodeURIComponent(org.id) + '/members', {
          method: 'POST',
          body: { username: name, role: role.value }
        })
          .then(function () {
            status.textContent = t('config.saved');
            account.value = '';
            paintOrgMembers(org, org.membersHolder);
          })
          .catch(function (error) {
            status.textContent = errorMessage(error);
          });
      }
    }, [
      el('div', { class: 'org-form-row' }, [
        account,
        role,
        el('button', { type: 'submit', class: 'btn', text: t('org.add') })
      ]),
      status
    ]);
  }

  /** The members — their role, and what may be done to them. */
  function paintOrgMembers(org, holder) {
    org.membersHolder = holder;
    clear(holder);
    request('/api/teams/' + encodeURIComponent(org.id) + '/members').then(function (members) {
      clear(holder);
      if (!members || !members.length) {
        holder.appendChild(el('p', { class: 'empty-hint', text: t('site.noMatch') }));
        return;
      }
      var table = el('table', { class: 'table' });
      table.appendChild(el('thead', {}, [
        el('tr', {}, [
          el('th', { scope: 'col', text: t('org.account') }),
          el('th', { scope: 'col', text: t('org.role') }),
          el('th', { scope: 'col' }, [])
        ])
      ]));
      var tbody = el('tbody');
      members.forEach(function (member) {
        var select = el('select', { class: 'select' }, ORG_ROLES.map(function (item) {
          return el('option', { value: item.value, text: t(item.word) });
        }));
        select.value = member.role;
        select.addEventListener('change', function () {
          request('/api/teams/' + encodeURIComponent(org.id) + '/members', {
            method: 'POST',
            body: { username: member.username, role: select.value }
          }).then(function () {
            paintOrgMembers(org, holder);
          }).catch(function (error) {
            select.value = member.role;
          });
        });
        tbody.appendChild(el('tr', {}, [
          el('td', { text: member.username }),
          el('td', {}, [member.role === 'team-owner' ? el('span', { text: orgRoleName(member.role) }) : select]),
          el('td', {}, [orgRemoveButton(org, member, holder)])
        ]));
      });
      table.appendChild(tbody);
      holder.appendChild(table);
    }).catch(function (error) {
      clear(holder);
      holder.appendChild(el('p', { class: 'empty-hint', text: errorMessage(error) }));
    });
  }

  /** The button that takes a member out. */
  function orgRemoveButton(org, member, holder) {
    if (member.role === 'team-owner') return el('span', { text: '' });
    return el('button', {
      type: 'button',
      class: 'btn btn-quiet',
      onclick: function () {
        request('/api/teams/' + encodeURIComponent(org.id) + '/members/' + encodeURIComponent(member.username), {
          method: 'DELETE'
        }).then(function () {
          paintOrgMembers(org, holder);
        }).catch(function (error) {
          holder.appendChild(el('p', { class: 'empty-hint', text: errorMessage(error) }));
        });
      }
    }, [el('span', { text: t('org.remove') })]);
  }

  /** The websites of the organization — **a list, read only**. */
  function paintOrgSites(org, holder) {
    clear(holder);
    request('/api/teams/' + encodeURIComponent(org.id) + '/websites').then(function (sites) {
      clear(holder);
      if (!sites || !sites.length) {
        holder.appendChild(el('p', { class: 'empty-hint', text: t('site.noMatch') }));
        return;
      }
      sites.forEach(function (site) {
        holder.appendChild(el('button', {
          type: 'button',
          class: 'org-item',
          onclick: function () { openSite(site.id); }
        }, [
          icon('globe', 'icon-sm'),
          el('span', { class: 'org-item-name', text: site.name || site.domain || site.id })
        ]));
      });
    }).catch(function (error) {
      clear(holder);
      holder.appendChild(el('p', { class: 'empty-hint', text: errorMessage(error) }));
    });
  }

  /** The button that deletes the organization — **the owner's**. */
  function orgDeleteButton(org) {
    var status = el('p', { class: 'config-status' });
    return el('div', { class: 'org-delete' }, [
      el('button', {
        type: 'button',
        class: 'btn btn-quiet',
        onclick: function () {
          request('/api/teams/' + encodeURIComponent(org.id), { method: 'DELETE' })
            .then(function () {
              state.orgId = null;
              openOrg();
            })
            .catch(function (error) {
              status.textContent = errorMessage(error);
            });
        }
      }, [el('span', { text: t('org.delete') })]),
      status
    ]);
  }

  /**
   * **The organization of a website** — and the way to move it.
   *
   * A website is not added to an organization: it is transferred there
   * (Umami's rule, and ours).
   */
  function orgTransferRow(siteId) {
    var holder = el('div', { class: 'org-transfer' });
    var select = el('select', { class: 'select' });
    var status = el('p', { class: 'config-status' });
    request('/api/teams').then(function (orgs) {
      select.innerHTML = '';
      (orgs || []).forEach(function (org) {
        select.appendChild(el('option', { value: org.id, text: org.name }));
      });
    }).catch(function () {});
    holder.appendChild(el('span', { class: 'config-switch-name', text: t('org.of') }));
    holder.appendChild(select);
    holder.appendChild(el('button', {
      type: 'button',
      class: 'btn',
      onclick: function () {
        if (!select.value) return;
        status.textContent = t('config.saving');
        request('/api/websites/' + encodeURIComponent(siteId) + '/transfer', {
          method: 'POST',
          body: { orgId: select.value }
        })
          .then(function () {
            status.textContent = t('config.saved');
          })
          .catch(function (error) {
            status.textContent = errorMessage(error);
          });
      }
    }, [el('span', { text: t('org.transfer') })]));
    holder.appendChild(status);
    return holder;
  }

  /**
   * **The API keys** — a way in that is not a session.
   *
   * The key is the account's: it opens the same doors the account opens
   * (Umami's rule). **The key comes back once** — only its hash is kept.
   */
  function apiKeyBox() {
    var holder = el('div', { class: 'keys' });
    var list = el('div', { class: 'keys-list' });
    var status = el('p', { class: 'config-status' });

    var load = function () {
      request('/api/me/api-keys').then(function (result) {
        clear(list);
        var keys = (result && result.apiKeys) || [];
        if (!keys.length) {
          list.appendChild(el('p', { class: 'empty-hint', text: t('site.noMatch') }));
          return;
        }
        var table = el('table', { class: 'table' });
        table.appendChild(el('thead', {}, [
          el('tr', {}, [
            el('th', { scope: 'col', text: t('keys.name') }),
            el('th', { scope: 'col', text: t('org.code') }),
            el('th', { scope: 'col', text: t('keys.used') }),
            el('th', { scope: 'col' }, [])
          ])
        ]));
        var tbody = el('tbody');
        keys.forEach(function (key) {
          tbody.appendChild(el('tr', {}, [
            el('td', { text: key.name }),
            el('td', {}, [el('code', { text: key.prefix + '…' })]),
            el('td', { text: key.lastUsedAt ? time(key.lastUsedAt) : t('keys.never') }),
            el('td', {}, [
              el('button', {
                type: 'button',
                class: 'btn btn-quiet',
                onclick: function () {
                  request('/api/me/api-keys/' + encodeURIComponent(key.id), { method: 'DELETE' })
                    .then(load)
                    .catch(function (error) {
                      status.textContent = errorMessage(error);
                    });
                }
              }, [icon('close', 'icon-sm')])
            ])
          ]));
        });
        table.appendChild(tbody);
        list.appendChild(table);
      }).catch(function (error) {
        clear(list);
        list.appendChild(el('p', { class: 'empty-hint', text: errorMessage(error) }));
      });
    };

    var name = el('input', { type: 'text', class: 'field-input', placeholder: t('keys.name') });
    var form = el('form', {
      class: 'org-form',
      onsubmit: function (event) {
        event.preventDefault();
        var value = name.value.trim();
        if (!value) return;
        request('/api/me/api-keys', { method: 'POST', body: { name: value } })
          .then(function (made) {
            name.value = '';
            load();
            // **The key comes back once** — it is shown here and nowhere else.
            status.textContent = made.key + ' — ' + t('keys.once');
          })
          .catch(function (error) {
            status.textContent = errorMessage(error);
          });
      }
    }, [
      el('div', { class: 'org-form-row' }, [
        name,
        el('button', { type: 'submit', class: 'btn', text: t('keys.create') })
      ])
    ]);

    holder.appendChild(el('h3', { class: 'card-title' }, [el('span', { text: t('keys.title') })]));
    holder.appendChild(el('p', { class: 'config-switch-what', text: t('keys.what') }));
    holder.appendChild(form);
    holder.appendChild(list);
    holder.appendChild(status);
    load();
    return holder;
  }

  function go(view) {
    if (view === 'wall') {
      closeSite();
      return;
    }
    if (view === 'uptime') {
      uptime.openUptime();
      return;
    }
    if (view === 'otel') {
      openOtel();
      return;
    }
    if (view === 'status') {
      openStatus();
      return;
    }
    if (view === 'settings') {
      openInstance();
      return;
    }
    if (view === 'org') {
      openOrg();
      return;
    }
  }


  /**
   * The **marked** traffic — the bots, the developer's own clicks — is not
   * part of the numbers. The dropdown asks for the kinds it wants to see: a
   * group and the kinds in it.
   */
  function markedPicker() {
    // The groups are rebuilt every time ⇒ the old ones are dropped first.
    markerGroups = [];
    var select = el('details', { class: 'marked-select', id: 'sumimi-markers' }, [
      el('summary', {}, [
        icon('marked', 'icon-sm'),
        el('span', { text: t('shell.marked') }),
        el('span', { class: 'marked-count', id: 'sumimi-marked-count' })
      ]),
      el('div', { class: 'marked-list' }, MARKER_GROUPS.map(function (group) {
        var kinds = group.kinds || [{ kind: group.kind, label: group.label }];
        var leaves = kinds.map(function (kind) { return kind.kind; });

        var groupBox = el('input', { type: 'checkbox' });
        var children = kinds.map(function (kind) {
          var box = el('input', { type: 'checkbox' });
          box.addEventListener('change', function () {
            if (box.checked) {
              if (state.markers.indexOf(kind.kind) === -1) state.markers.push(kind.kind);
            } else {
              state.markers = state.markers.filter(function (leaf) {
                return leaf !== kind.kind;
              });
            }
            syncMarkerBoxes();
            syncMarkedCount();
            reloadEverything();
          });
          return { box: box, leaf: kind.kind };
        });

        groupBox.addEventListener('change', function () {
          // Picking the group picks all of its kinds; unpicking unpicks them.
          state.markers = state.markers.filter(function (leaf) {
            return leaves.indexOf(leaf) === -1;
          });
          if (groupBox.checked) state.markers = state.markers.concat(leaves);
          syncMarkerBoxes();
          syncMarkedCount();
          reloadEverything();
        });

        markerGroups.push({ box: groupBox, leaves: leaves, children: children });

        return el('div', { class: 'marked-group' }, [
          el('label', { class: 'marked-item' }, [groupBox, group.label])
        ].concat(children.map(function (child) {
          return el('label', { class: 'marked-item marked-sub' }, [child.box, labelOf(child.leaf)]);
        })));
      }))
    ]);

    return select;
  }

  // --- the wall ------------------------------------------------------------

  /**
   * The wall: every website is one screen.
   *
   * The screens are loaded one website at a time and each is drawn as soon as
   * its own data is in — a slow website never holds up the others.
   */
  function renderWall() {
    if (!wallRoot) return;
    clear(wallRoot);

    if (state.tv) {
      renderTv();
      return;
    }

    // **The overview carries no settings of its own** ⇒ ⇒ ⇒ (the instance's
    // settings are in the list ⇒ ⇒ ⇒ — and they are not the overview's own
    // ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    setHeader({});

    // **The head of the wall says what is on screen** ⇒ ⇒ ⇒ (the window, the
    // comparison and how many websites ⇒ ⇒ ⇒) **and holds the controls** ⇒
    // ⇒ ⇒ (the window is one button now ⇒ ⇒ ⇒, not a strip of ten ⇒ ⇒ ⇒).
    var head = el('div', { class: 'wall-head' }, [
      el('p', { class: 'wall-sub', id: 'sumimi-wall-sub', text: '' }),
      el('div', { class: 'wall-tools' }, [
        el('div', { class: 'wall-controls' }, [
          rangePicker(),
          markedPicker()
        ]),
        el('div', { class: 'wall-status' }, [
          el('span', { id: 'sumimi-wall-live' }, [
            el('span', { class: 'lamp' }),
            el('span', { class: 'lamp-word', text: t('shell.live') })
          ]),
          el('span', {}, [
            el('span', { text: t('shell.updated') }),
            el('b', { id: 'sumimi-wall-age', text: '—' })
          ]),
          el('span', { class: 'clock', id: 'sumimi-clock', text: '--:--:--' })
        ]),
        el('div', { class: 'switch', role: 'group', 'aria-label': t('shell.screensPerRow') },
          [1, 2, 3].map(function (count) {
            return el('button', {
              type: 'button',
              class: (state.cols || autoCols(state.websites.length)) === count ? 'is-active' : '',
              text: String(count),
              'aria-label': count + ' screens per row',
              onclick: function () {
                state.cols = count;
                writeHashState();
                renderWall();
              }
            });
          }))
      ])
    ]);

    // **The marked traffic** — it changes the numbers ⇒ ⇒ ⇒ so it belongs
    // with the window, not with the page furniture ⇒ ⇒ ⇒.
    var grid = el('div', {
      class: 'wall-grid',
      'data-cols': String(state.cols || autoCols(state.websites.length))
    });

    wallRoot.appendChild(head);
    wallRoot.appendChild(grid);

    if (!state.websites.length) {
      wallRoot.appendChild(el('div', { class: 'wall-empty' }, [
        el('p', { class: 'empty-title', text: t('wall.none') }),
        el('p', { class: 'empty-hint', text: t('wall.noneHint') }),
        newWebsiteForm()
      ]));
      return;
    }

    orderedWebsites().forEach(function (website) {
      grid.appendChild(siteScreen(website, wallData[website.id]));
    });

    // **What is wrong with the instance** — said as soon as the dashboard
    // opens, not only on the self-check screen.
    renderWarnings();
  }

  /**
   * One screen of the wall: one website.
   * @param {object} website
   * @param {object} [data]  what has been loaded for it
   * @returns {HTMLElement}
   */
  function siteScreen(website, data) {
    // **The screen says what it draws** ⇒ ⇒ ⇒ (the numbers on the wall are
    // the numbers of the API ⇒ ⇒ ⇒ — and a test reads them here ⇒ ⇒ ⇒ to
    // hold them against the API's own answer ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    var stats = data && data.stats;
    if (stats) trace('the screen of ' + (website.domain || website.name || website.id) + ' ' +
      JSON.stringify({
        window: rangeWindow(),
        visitors: stats.visitors && stats.visitors.value,
        pageviews: stats.pageviews && stats.pageviews.value,
        views: stats.views && stats.views.value,
        bounces: stats.bounces && stats.bounces.value
      }));
    var failed = !!state.failed[website.id];
    var loading = !data;

    var screen = el('article', {
      class: 'screen' + (failed ? ' is-failed' : '') + (loading ? ' is-loading' : ''),
      tabindex: '0',
      role: 'button',
      draggable: 'true',
      'data-site': website.id,
      'aria-label': t('wall.open') + (website.name || website.domain || website.id),
      onclick: function () {
        // **A drag is not a click.**
        if (dragMoved) {
          dragMoved = false;
          return;
        }
        openSite(website.id);
      },
      ondragstart: function (event) {
        dragging = website.id;
        screen.classList.add('is-dragging');
        if (event.dataTransfer) {
          event.dataTransfer.effectAllowed = 'move';
          // Some browsers want something in the data transfer for the drag to
          // start at all.
          event.dataTransfer.setData('text/plain', website.id);
        }
      },
      ondragend: function () {
        dragging = null;
        screen.classList.remove('is-dragging');
      },
      ondragover: function (event) {
        if (!dragging || dragging === website.id) return;
        event.preventDefault();
        if (event.dataTransfer) event.dataTransfer.dropEffect = 'move';
        // Which half of the panel the pointer is on says whether the panel
        // goes before it or after it.
        var box = screen.getBoundingClientRect();
        var after = (event.clientX - box.left) > box.width / 2;
        screen.classList.toggle('is-after', after);
        screen.classList.toggle('is-before', !after);
      },
      ondragleave: function () {
        screen.classList.remove('is-after', 'is-before');
      },
      ondrop: function (event) {
        event.preventDefault();
        var after = screen.classList.contains('is-after');
        screen.classList.remove('is-after', 'is-before');
        if (!dragging || dragging === website.id) return;
        dragMoved = true;
        moveWebsite(dragging, website.id, after);
        dragging = null;
      },
      onkeydown: function (event) {
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          openSite(website.id);
        }
      }
    });

    var traffic = data && data.stats && data.stats.pageviews && data.stats.pageviews.value;

    screen.appendChild(el('div', { class: 'screen-head' }, [
      el('span', { class: 'screen-favicon' }, [siteMark(website)]),
      el('div', { class: 'screen-id' }, [
        el('h2', { class: 'screen-name' }, [
          traffic ? el('span', { class: 'lamp' }) : null,
          el('span', { text: website.name || website.domain || website.id })
        ]),
        el('p', { class: 'screen-domain', text: website.domain || '' })
      ]),
      el('button', {
        type: 'button',
        class: 'screen-tv',
        title: t('wall.tvTitle'),
        'aria-label': t('wall.open') + (website.name || website.domain || website.id) + ' on the information screen',
        onclick: function (event) {
          event.stopPropagation();
          openTv(website.id);
        }
      }, [t('wall.tv')])
    ]));

    var chart = el('div', { class: 'screen-chart' });
    screen.appendChild(chart);
    if (data) drawSpark(chart, data.raw || data.series || []);

    // **The panel leads with one number** ⇒ ⇒ ⇒ (the visitors — the number
    // the person in front of the wall reads first ⇒ ⇒ ⇒) **and the change
    // belongs to that number** ⇒ ⇒ ⇒ (a change on a metric nobody leads
    // with is a change nobody sees ⇒ ⇒ ⇒).
    var stats = data && data.stats;
    var lead = stats && stats.visitors;

    var metrics = el('div', { class: 'screen-metrics' });
    [
      [t('metric.pageviews'), stats && stats.pageviews],
      [t('metric.views'), stats && stats.views],
      [t('metric.bounceRate'), null]
    ].forEach(function (pair) {
      // **The number stays a number** ⇒ ⇒ ⇒ (it was written out first ⇒ ⇒ ⇒
      // and "59,326" is not a number ⇒ ⇒ ⇒ — the abbreviation then made it
      // zero ⇒ ⇒ ⇒ and the panel showed nothing ⇒ ⇒ ⇒).
      var amount = null;
      var suffix = '';
      if (pair[1] && typeof pair[1].value === 'number') amount = pair[1].value;
      // **The bounce is a rate, not a count** ⇒ ⇒ ⇒ (45 bounces next to 222
      // visits is a number nobody can read ⇒ ⇒ ⇒ — 20% is the answer).
      if (!pair[1] && stats && stats.views && stats.views.value) {
        amount = Math.round((stats.bounces.value / stats.views.value) * 1000) / 10;
        suffix = '%';
      }
      var value = amount === null ? '—' : smartNum(amount) + suffix;
      metrics.appendChild(el('div', { class: 'screen-metric' }, [
        el('p', { class: 'screen-label', text: pair[0] }),
        // **Nothing yet is a dash, not a zero** ⇒ ⇒ ⇒ (a wall that says 0
        // before the first answer is lying ⇒ ⇒ ⇒ and a site with no traffic
        // in the window is a different thing altogether ✓).
        el('p', {
          class: 'screen-value',
          title: amount === null ? '' : num(amount) + suffix,
          text: data ? value : '—'
        })
      ]));
    });

    screen.appendChild(el('div', { class: 'screen-foot' }, [
      el('div', { class: 'screen-lead' }, [
        // **The change sits with the name of the metric** ⇒ ⇒ ⇒ (beside the
        // number it took the width the three small numbers needed ⇒ ⇒ ⇒ —
        // and they ran into each other ⇒ ⇒ ⇒).
        el('div', { class: 'screen-lead-head' }, [
          el('p', { class: 'screen-lead-label', text: t('metric.visitors') }),
          data ? screenDelta(stats, 'visitors') : null
        ]),
        el('p', { class: 'screen-lead-value', title: data ? num(lead && lead.value) : '', text: data ? smartNum(lead && lead.value) : '—' })
      ]),
      metrics
    ]));

    // **A panel that could not be loaded says so** ⇒ ⇒ ⇒ (it keeps the
    // numbers it had ⇒ ⇒ ⇒ but they are marked as old ⇒ ⇒ ⇒ and nobody
    // reads them as current ✓).
    if (failed) {
      screen.appendChild(el('p', { class: 'screen-stale', text: t('wall.staleNote') }));
    }

    return screen;
  }

  /**
   * Draw again when the box changes.
   *
   * **The box of a curve settles after the first answer arrives** ⇒ ⇒ ⇒ (the
   * information screen fills its window, the wall's panels find their rows ⇒
   * ⇒ ⇒) — and a curve drawn in the wrong box is a squashed curve ⇒ ⇒ ⇒.
   *
   * The guard is two pixels: the redraw changes the box a little, and the
   * observer must not chase its own tail.
   * @param {HTMLElement} host
   * @param {Function} redraw
   */
  function observeBox(host, redraw) {
    if (!host || host._sumimiObserver || !window.ResizeObserver) return;
    var last = { w: 0, h: 0 };
    host._sumimiObserver = new ResizeObserver(function (entries) {
      var rect = entries[0] && entries[0].contentRect;
      if (!rect) return;
      if (Math.abs(rect.width - last.w) < 2 && Math.abs(rect.height - last.h) < 2) return;
      last = { w: rect.width, h: rect.height };
      redraw();
    });
    host._sumimiObserver.observe(host);
  }

  /**
   * The world map — a file of paths, and only the pages that need it load it.
   * @returns {Promise<object>}
   */
  function loadMap() {
    if (window.SUMIMI_MAP) return Promise.resolve(window.SUMIMI_MAP);
    if (mapLoading) return mapLoading;
    mapLoading = new Promise(function (resolve, reject) {
      var script = document.createElement('script');
      script.src = APP_BASE + 'sumimi-map.js';
      script.onload = function () { resolve(window.SUMIMI_MAP); };
      script.onerror = function () { reject(new Error('the map did not load')); };
      document.head.appendChild(script);
    });
    return mapLoading;
  }

  var mapLoading = null;

  /**
   * How many panels on a row, when the reader has not said.
   *
   * **The wall fills the window** ⇒ ⇒ ⇒ (eight websites in two columns gave
   * every panel a strip of curve and nothing else ⇒ ⇒ ⇒ — three columns
   * gives them room ⇒ ⇒ ⇒).
   * @param {number} count
   * @returns {number}
   */
  function autoCols(count) {
    if (count <= 1) return 1;
    if (count <= 4) return 2;
    return 3;
  }

  /**
   * The change of one metric against the previous period, as a small pill.
   * @param {object} stats
   * @param {string} [key]  the metric; the pageviews when it is not said
   * @returns {HTMLElement}
   */
  function screenDelta(stats, key) {
    if (state.range === 'all') return null;
    var metric = stats && stats[key || 'pageviews'];
    // **There is no change when there is no period to compare with** ⇒ ⇒ ⇒
    // (the server says so now ⇒ ⇒ ⇒ — before, it said "+100%" ⇒ ⇒ ⇒, which
    // reads as "the traffic doubled" ⇒ ⇒ ⇒ when the truth is that there was
    // no traffic before at all ⇒ ⇒ ⇒).
    if (!metric || typeof metric.change !== 'number') return null;
    var change = metric.change;
    // **A change of a thousand per cent is not a change** ⇒ ⇒ ⇒ (it means
    // the period before had almost nothing in it ⇒ ⇒ ⇒ — "▲ 201278.1%" is
    // arithmetically true and practically a lie ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ no number, no comparison.
    if (Math.abs(change) > 999) return null;
    var kind = change > 0 ? 'up' : change < 0 ? 'down' : 'flat';
    return el('span', {
      class: 'screen-delta is-' + kind,
      title: t('site.vsPrevious'),
      text: (change > 0 ? '▲ ' : change < 0 ? '▼ ' : '') + Math.abs(change).toFixed(1) + '%'
    });
  }

  /**
   * Load the wall: the list of websites, then the data of each.
   */
  function loadWall() {
    trace('load the wall');
    startLoading();
    setWallState(true);
    lastLoad = { count: 0, server: 0, total: 0 };
    var started = Date.now();

    return Promise.all([request('/api/websites'), request('/api/dashboard')])
      .then(function (results) {
        var websites = results[0];
        var settings = results[1];
        state.websites = Array.isArray(websites) ? websites : [];
        state.order = (settings && Array.isArray(settings.order)) ? settings.order : [];
        // **The bar on the left learns about the websites** ⇒ ⇒ ⇒ (it is the
        // place they are collected ⇒ ⇒ ⇒).
        renderShell();

        // Keep the open site only if it is still there.
        if (state.openSiteId && !findWebsite(state.openSiteId)) {
          state.openSiteId = null;
        }

        // **The last numbers stay** ⇒ ⇒ ⇒ (a network blip must not wipe
        // the wall ⇒ ⇒ ⇒ — the panels are marked stale instead ✓ ⇒ ⇒ ⇒).
        renderWall();
        syncWallSubtitle();

        if (!state.websites.length) {
          stopLoading();
          return null;
        }

        return Promise.all(state.websites.map(function (website) {
          return loadWallSite(website);
        }));
      })
      .then(function () {
        stopLoading();
        setWallState(false);
        lastLoad.total = Date.now() - started;
        state.lastSuccess = Date.now();
        syncLiveState();
        showTiming();
        loadStatus();
      })
      .catch(function (error) {
        stopLoading();
        setWallState(false);
        if (error instanceof ApiError && error.status === 401) {
          handleUnauthorized();
          return;
        }
        if (!wallRoot) return;
        clear(wallRoot);
        wallRoot.appendChild(el('div', { class: 'wall-empty' }, [
          el('p', { class: 'empty-title', text: t('wall.cannotLoad') }),
          el('p', { class: 'empty-hint', text: errorMessage(error) }),
          el('button', {
            type: 'button',
            class: 'btn',
            onclick: function () { loadWall(); }
          }, [t('wall.tryAgain')])
        ]));
      });
  }

  /** The website of an id, or null. */
  function findWebsite(id) {
    for (var i = 0; i < state.websites.length; i++) {
      if (state.websites[i].id === id) return state.websites[i];
    }
    return null;
  }

  /**
   * Load one website's numbers and draw its screen.
   * @param {object} website
   * @returns {Promise<void>}
   */
  function loadWallSite(website) {
    var id = encodeURIComponent(website.id);
    var period = rangeWindow();
    var query = statsQuery(period);

    // **The panel draws two things** ⇒ ⇒ — the numbers and the curve ⇒ ⇒ —
    // so the panel asks for two things ⇒ ⇒ (the three breakdowns were left
    // over from the panels that had their little lists ⇒ ⇒ — and they were
    // asked for every thirty seconds, for every site, and never drawn ⇒ ⇒).
    return Promise.all([
      request('/api/websites/' + id + '/stats' + query),
      request('/api/websites/' + id + '/stats/timeseries' + query)
    ]).then(function (results) {
      wallData[website.id] = {
        stats: results[0],
        series: fillBuckets(results[1], period),
        // **The curve of the wall is the data's own shape** ⇒ ⇒ ⇒ (the strip
        // fills every bucket of the window ⇒ ⇒ ⇒ — and the window of
        // "everything" is fifty-six years ⇒ ⇒ ⇒, so the traffic was a sliver
        // at the right of a curve that started in 1970 ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
        raw: results[1]
      };
      delete state.failed[website.id];
      paintWallSite(website);
    }).catch(function (error) {
      if (error instanceof ApiError && error.status === 401) {
        handleUnauthorized();
        return;
      }
      // **The failure is recorded** ⇒ ⇒ ⇒ the panel keeps its numbers and
      // says they are old ⇒ ⇒ ⇒ (swallowing it would leave a green lamp
      // over yesterday's numbers ✓ ⇒ ⇒ ⇒ which is the worst thing a wall
      // can do ✓).
      state.failed[website.id] = true;
      paintWallSite(website);
    });
  }

  /** Redraw one screen of the wall with the data that has arrived. */
  function paintWallSite(website) {
    if (!wallRoot) return;
    var grid = wallRoot.querySelector('.wall-grid');
    if (!grid) return;

    var screens = grid.querySelectorAll('.screen');
    for (var i = 0; i < screens.length; i++) {
      if (screens[i].getAttribute('data-site') === website.id) {
        var fresh = siteScreen(website, wallData[website.id]);
        fresh.setAttribute('data-site', website.id);
        grid.replaceChild(fresh, screens[i]);
        return;
      }
    }

    var screen = siteScreen(website, wallData[website.id]);
    screen.setAttribute('data-site', website.id);
    grid.appendChild(screen);
  }

  /**
   * The clock in the wall's header, and the moment the numbers last arrived.
   */
  function startClock() {
    var tick = function () {
      var clock = document.getElementById('sumimi-clock');
      if (clock) {
        var now = new Date();
        clock.textContent = now.toLocaleTimeString('en-GB', { hour12: false });
      }
      // **The wall's own freshness** — it changes with the clock, not with
      // the load ⇒ ⇒ ⇒ so a screen that stopped updating says so even when
      // nothing else happens ✓.
      syncLiveState();
      var age = document.getElementById('sumimi-wall-age');
      if (age) age.textContent = ageText();
    };
    tick();
    window.setInterval(tick, 1000);
  }

  /** Say that the numbers are on the way, and then that they are here. */
  function setWallState(busy) {
    var live = document.getElementById('sumimi-wall-live');
    if (live) {
      var lamp = live.querySelector('.lamp');
      if (lamp) lamp.classList.toggle('is-busy', busy);
    }
    if (busy) return;

    var updated = document.getElementById('sumimi-wall-updated');
    if (updated) {
      updated.textContent = new Date().toLocaleTimeString('en-GB', { hour12: false });
    }
  }

  /**
   * Whether the numbers on the wall are fresh.
   *
   * **A screen that quietly stops updating must stop saying "live"** ⇒ ⇒ ⇒
   * (the lamp turns amber and the word changes ⇒ ⇒ ⇒ and nobody reads a
   * number off a wall that thinks it is current ✓).
   */
  function syncLiveState() {
    var live = document.getElementById('sumimi-wall-live');
    if (!live) return;

    var stale = state.lastSuccess > 0 && (Date.now() - state.lastSuccess) > 2 * REFRESH_MS;
    // **A panel that failed is a stale wall** ⇒ ⇒ ⇒ (the lamp must not say
    // "live" over numbers that did not arrive ⇒ ⇒ ⇒).
    if (Object.keys(state.failed).length) stale = true;
    var lamp = live.querySelector('.lamp');
    if (lamp) lamp.classList.toggle('is-stale', stale);
    var words = live.querySelector('.lamp-word');
    if (words) words.textContent = stale ? t('shell.stale') : t('shell.live');
  }

  /**
   * How old the numbers on the screen are.
   *
   * **The age, not the time of day** ⇒ ⇒ ⇒ (a reader wants to know whether
   * the screen is current ⇒ ⇒ ⇒ and the clock is already there for the
   * time ✓ ⇒ ⇒ ⇒).
   * @returns {string}
   */
  function ageText() {
    if (!state.lastSuccess) return '—';
    var seconds = Math.max(0, Math.round((Date.now() - state.lastSuccess) / 1000));
    if (seconds < 60) return t('shell.secondsAgo').replace('{n}', String(seconds));
    if (seconds < 3600) return t('shell.minutesAgo').replace('{n}', String(Math.round(seconds / 60)));
    return t('shell.hoursAgo').replace('{n}', String(Math.round(seconds / 3600)));
  }

  /**
   * Say what the load cost.
   *
   * The number is the slowest query on the server; the whole load, measured
   * here, is in the tooltip.
   */
  function showTiming() {
    var text = lastLoad.server ? lastLoad.server + ' ms' : '—';

    var age = document.getElementById('sumimi-wall-age');
    if (age) age.textContent = ageText();

    var site = document.getElementById('sumimi-site-timing');
    if (site) {
      site.textContent = text;
      site.title = lastLoad.count + ' queries · the slowest took ' + text +
        ' on the server; the whole screen took ' + lastLoad.total + ' ms here';
    }
  }

  /** The line under the wall's title: what the window is. */
  function syncWallSubtitle() {
    var subtitle = document.getElementById('sumimi-wall-sub');
    if (!subtitle) return;

    var basis = state.range === 'all'
      ? t('compare.basisAll')
      : tp('compare.basis', rangeLength(state.range));
    subtitle.textContent = rangeLabel() + ' · ' + basis + ' · ' + state.websites.length + ' ' +
      t(state.websites.length === 1 ? 'wall.website' : 'wall.websites');
  }

  /**
   * Refresh on a timer.
   *
   * **Whatever is on screen refreshes** — the wall, the site view and the
   * information screen alike ⇒ ⇒ (a screen that quietly stops updating while
   * it still says "live" is the worst thing a wall can do ✓ ⇒ ⇒ ⇒ so the
   * timer follows what is open ✓).
   */
  function scheduleRefresh() {
    if (refreshTimer) {
      window.clearTimeout(refreshTimer);
      refreshTimer = null;
    }
    if (!state.autoRefresh) return;
    refreshTimer = window.setTimeout(function () {
      // **Whatever is on screen refreshes itself** ⇒ ⇒ ⇒ (the wall used to
      // be reloaded whatever was open ⇒ ⇒ ⇒ — the health page became the
      // wall thirty seconds after it opened ⇒ ⇒ ⇒).
      if (state.tv) {
        loadTv();
      } else if (state.view === 'uptime') {
        uptime.loadUptime();
      } else if (state.view === 'otel') {
        loadOtel();
      } else if (state.view === 'status') {
        loadStatus().then(refreshStatus);
      } else if (state.view === 'sessions' || state.view === 'events') {
        loadLog(state.view);
      } else if (state.openSiteId) {
        loadSite();
      } else {
        loadWall();
      }
      scheduleRefresh();
    }, REFRESH_MS);
  }


  // --- the information screen (the television) -----------------------------

  /**
   * The information screen: **one website, the whole window**.
   *
   * It is the wall's panel blown up to the size of a television — the same
   * numbers, the same curve, the same three breakdowns, but big enough to
   * read from across a room. It is still one document: the URL carries the
   * website, so a television can be pointed at it and left there.
   */
  function openTv(siteId) {
    // The wall keeps its own window; the site brings its own.
    saveView(state.wallView);
    state.tv = true;
    state.view = 'tv';
    syncTitle();
    state.openSiteId = siteId;
    useView(viewOf(siteId));
    writeHashState();
    renderShell();
    renderTv();
    loadTv();
    scheduleTvRotation();
  }

  /** Back to the wall. */
  function closeTv() {
    if (state.openSiteId) saveView(viewOf(state.openSiteId));
    state.tv = false;
    state.view = 'wall';
    state.openSiteId = null;
    syncTitle();
    useView(state.wallView);
    writeHashState();
    if (tvTimer) {
      window.clearTimeout(tvTimer);
      tvTimer = null;
    }
    renderShell();
    loadWall();
  }

  /**
   * Draw the information screen.
   *
   * The layout is the one a screen in a control room has: what it is at the
   * top, the curve in the middle, the numbers under it, the rankings at the
   * bottom.
   */
  function renderTv() {
    if (!wallRoot) return;
    clear(wallRoot);
    wallRoot.className = 'wall is-tv';

    var website = findWebsite(state.openSiteId);

    if (!website) {
      wallRoot.appendChild(el('div', { class: 'wall-empty' }, [
        el('p', { class: 'empty-title', text: t('tv.none') }),
        el('p', { class: 'empty-hint', text: t('tv.noneHint') })
      ]));
      return;
    }

    var data = tvData && tvData.website === website.id ? tvData : null;
    var panels = state.panels;

    // --- the head ---
    var rotateSelect = el('select', {
      class: 'select',
      title: t('tv.rotate'),
      onchange: function () {
        state.tvRotate = parseInt(rotateSelect.value, 10) || 0;
        writeHashState();
        scheduleTvRotation();
      }
    }, [
      el('option', { value: '0', text: t('tv.rotateOff') }),
      el('option', { value: '15', text: t('tv.every15') }),
      el('option', { value: '30', text: t('tv.every30') }),
      el('option', { value: '60', text: t('tv.every60') })
    ]);
    rotateSelect.value = String(state.tvRotate);

    var head = el('div', { class: 'tv-head' }, [
      el('div', { class: 'tv-id' }, [
        el('span', { class: 'lamp' }),
        el('div', {}, [
          el('h1', { class: 'tv-name', text: website.name || website.domain || website.id }),
          el('p', { class: 'tv-domain', text: website.domain || '' })
        ])
      ]),
      el('div', { class: 'tv-window' }, [
        el('span', { text: rangeLabel() }),
        el('span', { class: 'tv-delta', text: data ? deltaText(data.stats) : '' })
      ]),
      el('div', { class: 'tv-tools' }, [
        // **When the numbers arrived** ⇒ ⇒ ⇒ (a screen left running for a
        // week must not look live when it is not ⇒ ⇒ ⇒).
        el('span', { class: 'wall-status tv-status' }, [
          el('span', { id: 'sumimi-wall-live' }, [
            el('span', { class: 'lamp' }),
            el('span', { class: 'lamp-word', text: t('shell.live') })
          ]),
          el('span', {}, [
            el('span', { text: t('shell.updated') }),
            el('b', { id: 'sumimi-wall-age', text: '—' })
          ])
        ]),
        // **One clock, and it is live** ⇒ ⇒ ⇒ (there were three of them in
        // the document ⇒ ⇒ ⇒ and only the first was written to ⇒ ⇒ ⇒ — so
        // one of them sat at "--:--:--" for ever ⇒ ⇒ ⇒, and a frozen readout
        // on a screen that runs all night is a failure signal ⇒ ⇒ ⇒).
        el('span', { class: 'clock', id: 'sumimi-clock', text: '--:--:--' }),
        // **The controls are behind one button** ⇒ ⇒ ⇒ (the person on the
        // sofa is there to read the screen ⇒ ⇒ ⇒ — nine buttons of the same
        // weight in the header is a remote control on the cushion ⇒ ⇒ ⇒).
        el('details', { class: 'tv-more' }, [
          el('summary', { class: 'btn btn-icon', title: t('tv.display'), 'aria-label': t('tv.display') }, ['\u2630']),
          el('div', { class: 'tv-more-box' }, [
            el('div', { class: 'tv-panels' }, PANEL_DEFS.map(function (panel) {
              return el('button', {
                type: 'button',
                class: 'btn btn-sm' + (panels[panel.key] ? ' is-active' : ''),
                title: panelLabel(panel),
                'aria-pressed': panels[panel.key] ? 'true' : 'false',
                onclick: function () {
                  panels[panel.key] = !panels[panel.key];
                  saveView(currentView());
                  renderTv();
                  loadTv();
                }
              }, [panelLabel(panel)]);
            })),
            el('div', { class: 'tv-more-row' }, [
              el('label', { class: 'tv-more-label', text: t('tv.rotate') }),
              rotateSelect
            ]),
            el('button', {
              type: 'button',
              class: 'btn btn-sm',
              title: t('config.title'),
              'aria-label': t('config.title'),
              onclick: function () {
                openConfig(website.id);
              }
            }, [t('config.title')])
          ])
        ]),
        el('button', {
          type: 'button',
          class: 'btn btn-sm',
          title: t('tv.full'),
          'aria-label': t('tv.full'),
          onclick: function () {
            if (document.fullscreenElement) {
              if (document.exitFullscreen) document.exitFullscreen();
            } else if (document.documentElement.requestFullscreen) {
              document.documentElement.requestFullscreen();
            }
          }
        }, [t('tv.full')]),
        el('button', {
          type: 'button',
          class: 'btn btn-icon',
          title: t('tv.back'),
          'aria-label': t('tv.back'),
          onclick: function () {
            closeTv();
          }
        }, ['\u2715'])
      ])
    ]);

    wallRoot.appendChild(head);

    // --- the curve ---
    if (panels.chart) {
      var chart = el('div', { class: 'tv-chart', id: 'sumimi-tv-chart' });
      wallRoot.appendChild(chart);
      drawChart(chart, (data && data.series) || [], (data && data.previous) || null);
    }

    // --- the numbers ---
    var metrics = el('div', { class: 'tv-metrics' });
    [
      [t('metric.pageviews'), data && data.stats && data.stats.pageviews],
      [t('metric.visitors'), data && data.stats && data.stats.visitors],
      [t('metric.views'), data && data.stats && data.stats.views],
      [t('metric.bounce'), data && data.stats && data.stats.bounces],
      [t('metric.avgVisit'), data && data.stats && data.stats.visitDuration]
    ].forEach(function (pair) {
      var metric = pair[1];
      var value = metric && typeof metric.value === 'number' ? metric.value : 0;
      var hasChange = metric && typeof metric.change === 'number';
      var change = hasChange ? metric.change : 0;
      // A bounce rate going up is not good news, so its colour is inverted.
      var positive = pair[0] === t('metric.bounce') ? change <= 0 : change >= 0;
      var kind = change > 0 ? 'up' : change < 0 ? 'down' : 'flat';

      metrics.appendChild(el('div', { class: 'tv-metric' }, [
        el('p', { class: 'tv-label', text: pair[0] }),
        el('p', {
          class: 'tv-value',
          title: num(value),
          text: pair[0] === t('metric.avgVisit') ? duration(value) : smartNum(value)
        }),
        el('p', {
          class: 'tv-metric-delta is-' + kind + (positive ? ' is-positive' : ' is-negative'),
          text: hasChange
            ? (change > 0 ? '▲ ' : change < 0 ? '▼ ' : '— ') + Math.abs(change).toFixed(1) + '%'
            : '— ' + t('site.newTraffic')
        })
      ]));
    });
    if (panels.numbers) wallRoot.appendChild(metrics);

    // --- the rankings ---
    var wanted = [];
    if (panels.pages) wanted.push(tvList('Top pages', data && data.pages, 'url', 'pages'));
    if (panels.sources) wanted.push(tvList(t('panel.sources'), data && data.referrers, 'name', 'referrers'));
    if (panels.regions) wanted.push(tvList(t('panel.regions'), data && data.regions, 'name', 'regions'));

    if (wanted.length) {
      wallRoot.appendChild(el('div', { class: 'tv-lists' }, wanted));
    }
  }

  /**
   * One ranking on the information screen: the biggest five, with their bars.
   * @param {string} title
   * @param {Array} rows
   * @param {string} key
   * @returns {HTMLElement}
   */
  function tvList(title, rows, key, endpoint) {
    var list = el('div', { class: 'tv-list' }, []);
    var head = el('p', { class: 'tv-label' }, [el('span', { text: title })]);
    // **The ranking is a long list** ⇒ ⇒ ⇒ — so it has a search too ⇒ ⇒ ⇒.
    if (endpoint) {
      head.appendChild(searchBox(title, 'tv-' + endpoint, function (term, onResult) {
        breakdownSearch(endpoint, term, onResult);
      }, function (found) {
        paint(found === null ? items : found);
      }));
    }
    list.appendChild(head);

    var items = Array.isArray(rows) ? rows.slice(0, 5) : [];

    /** Draw the rows — the ones that match, when there is a search. */
    function paint(rows) {
      Array.prototype.slice.call(list.querySelectorAll('.tv-row')).forEach(function (row) {
        row.remove();
      });
      if (!rows.length) {
        list.appendChild(el('p', { class: 'tv-empty', text: '—' }));
        return;
      }
      var top = rows[0].value || 1;
      rows.slice(0, 5).forEach(function (row) {
        var label = key === 'url' ? (row.url || row.name || '') : row.name;
        var width = top ? Math.max(2, Math.round((row.value / top) * 100)) : 0;
        list.appendChild(el('div', { class: 'tv-row' }, [
          el('span', { class: 'tv-row-name', text: shortUrl(label) }),
          el('span', { class: 'tv-row-bar' }, [el('span', { style: 'width:' + width + '%' })]),
          el('span', { class: 'tv-row-value', text: num(row.value) })
        ]));
      });
    }

    if (!items.length) {
      list.appendChild(el('p', { class: 'tv-empty', text: '—' }));
      return list;
    }

    paint(items);
    return list;
  }

  /** The change against the previous period, as a short phrase. */
  function deltaText(stats) {
    var metric = stats && stats.pageviews;
    // **There is no change when there is no period to compare with** ⇒ ⇒ ⇒.
    if (!metric || typeof metric.change !== 'number') return t('site.newTraffic');
    var change = metric.change;
    if (!change) return 'level with the previous period';
    return (change > 0 ? '+' : '') + change.toFixed(1) + '% ' + t('site.vsPrevious');
  }

  /** Load the numbers of the website on the information screen. */
  function loadTv() {
    var website = findWebsite(state.openSiteId);
    if (!website) return;

    var id = encodeURIComponent(website.id);
    var period = rangeWindow();
    var query = statsQuery(period);
    var panels = state.panels;
    startLoading();
    setWallState(true);

    // **Only what is on the screen is asked for** — a screen that shows no
    // numbers does not run the query that fetches them.
    var wanted = [];
    var add = function (key, path) {
      wanted.push({ key: key, promise: request('/api/websites/' + id + path) });
    };
    if (panels.numbers) add('stats', '/stats' + query);
    if (panels.chart) add('series', '/stats/timeseries' + query);
    if (panels.pages) add('pages', '/stats/pages' + query + '&limit=' + BREAKDOWN_LIMIT);
    if (panels.sources) add('referrers', '/stats/referrers' + query + '&limit=' + BREAKDOWN_LIMIT);
    if (panels.regions) add('regions', '/stats/regions' + query + '&limit=' + BREAKDOWN_LIMIT);

    // The period before, for the dashed line — when the screen asks for it.
    var previous = (panels.compare && panels.chart && state.range !== 'all') ? previousWindow() : null;
    if (previous) {
      wanted.push({ key: 'previous', promise: request('/api/websites/' + id + '/stats/timeseries' + statsQuery(previous)) });
    }

    Promise.all(wanted.map(function (item) { return item.promise; }))
      .then(function (results) {
        stopLoading();
        setWallState(false);

        var data = { website: website.id };
        wanted.forEach(function (item, index) {
          data[item.key] = results[index];
        });
        // **The gaps are filled here** ⇒ ⇒ ⇒ (the server sends the buckets
        // that have rows ⇒ ⇒ ⇒ and a bar chart of those is a row of
        // separate bars ⇒ ⇒ ⇒).
        if (data.series) data.series = fillBuckets(data.series, period);
        if (data.previous) data.previous = fillBuckets(data.previous, previous);
        tvData = data;
        renderTv();
      }).catch(function (error) {
      stopLoading();
      setWallState(false);
      if (error instanceof ApiError && error.status === 401) {
        handleUnauthorized();
        return;
      }
      if (!wallRoot) return;
      clear(wallRoot);
      wallRoot.appendChild(el('div', { class: 'wall-empty' }, [
        el('p', { class: 'empty-title', text: t('site.cannotLoad') }),
        el('p', { class: 'empty-hint', text: errorMessage(error) })
      ]));
    });
  }

  /** Move to the next website, when the screen is set to rotate. */
  function scheduleTvRotation() {
    if (tvTimer) {
      window.clearTimeout(tvTimer);
      tvTimer = null;
    }
    if (!state.tv || !state.tvRotate || state.websites.length < 2) return;

    tvTimer = window.setTimeout(function () {
      // **The wall's own order** ⇒ ⇒ ⇒ (the television walks the same
      // websites, in the same order, as the wall ⇒ ⇒ ⇒ — two screens, one
      // arrangement ✓ ⇒ ⇒ ⇒).
      var websites = orderedWebsites();
      var index = 0;
      for (var i = 0; i < websites.length; i++) {
        if (websites[i].id === state.openSiteId) {
          index = i;
          break;
        }
      }
      var next = websites[(index + 1) % websites.length];
      if (next) {
        state.openSiteId = next.id;
        writeHashState();
        loadTv();
      }
      scheduleTvRotation();
    }, state.tvRotate * 1000);
  }


  // --- the configuration of one website -----------------------------------

  /**
   * Open the configuration of one website.
   *
   * A layer over whatever is on screen: what the site is called, the
   * switches the server keeps for it, the window it opens with, and the
   * panels its information screen shows.
   *
   * The switches come from the server (`/api/switches`) — the same list the
   * API validates against — so the page cannot offer a switch the server
   * does not know.
   */
  function openConfig(siteId) {
    closeConfig();
    state.view = 'settings';
    // **A website's settings are that website's page** ⇒ ⇒ ⇒ (so the bar says
    // the website, not the instance's settings ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    state.openSiteId = siteId;
    writeHashState();
    syncSide();

    var website = findWebsite(siteId);
    if (!website) return;

    var view = viewOf(siteId);
    var settings = website.settings && typeof website.settings === 'object' ? website.settings : {};

    // --- the site's own fields ---
    var nameInput = el('input', { type: 'text', class: 'field-input', value: website.name });
    var domainInput = el('input', { type: 'text', class: 'field-input', value: website.domain || '' });
    var retentionInput = el('input', { type: 'number', class: 'field-input', value: String(website.retentionDays || 0) });
    var regionInput = el('input', { type: 'text', class: 'field-input', value: website.regionHeader || '' });

    // --- the switches ---
    var rows = [];
    var switchesBox = el('div', { class: 'config-switches' }, [
      el('p', { class: 'empty-hint', text: t('config.reading') })
    ]);
    request('/api/switches').then(function (result) {
      clear(switchesBox);
      var list = result && result.switches ? result.switches : [];
      list.forEach(function (item) {
        var row = switchRow(item, settings);
        rows.push(row);
        switchesBox.appendChild(row.element);
      });
    }).catch(function (error) {
      clear(switchesBox);
      switchesBox.appendChild(el('p', { class: 'empty-hint', text: errorMessage(error) }));
    });

    // --- the window it opens with ---
    var rangeSelect = el('select', { class: 'select' }, RANGES.map(function (range) {
      return el('option', { value: range.id, text: range.label });
    }));
    rangeSelect.value = view.range;
    rangeSelect.addEventListener('change', function () {
      view.range = rangeSelect.value;
      view.custom = null;
      saveView(view);
      if (state.openSiteId === siteId) {
        useView(view);
        syncRangeButtons();
        writeHashState();
        reloadEverything();
      }
    });

    // --- the panels of its information screen ---
    var panelsBox = el('div', { class: 'config-panels' }, PANEL_DEFS.map(function (panel) {
      var box = el('input', { type: 'checkbox' });
      box.checked = !!view.panels[panel.key];
      box.addEventListener('change', function () {
        view.panels[panel.key] = box.checked;
        saveView(view);
        if (state.tv && state.openSiteId === siteId) renderTv();
      });
      return el('label', { class: 'config-panel' }, [box, panelLabel(panel)]);
    }));

    var status = el('p', { class: 'config-status' });

    var save = el('button', {
      type: 'button',
      class: 'btn btn-primary',
      onclick: function () {
        status.textContent = t('config.saving');
        var body = {
          name: nameInput.value.trim(),
          domain: domainInput.value.trim() || null,
          retention_days: parseInt(retentionInput.value, 10) || 0,
          region_header: regionInput.value.trim() || null,
          settings: collectSettings(rows)
        };
        request('/api/websites/' + encodeURIComponent(siteId), { method: 'PATCH', body: body })
          .then(function (updated) {
            for (var i = 0; i < state.websites.length; i++) {
              if (state.websites[i].id === siteId) state.websites[i] = updated;
            }
            status.textContent = t('config.saved');
            renderWall();
            if (state.openSiteId === siteId && !state.tv) loadSite();
          })
          .catch(function (error) {
            status.textContent = errorMessage(error);
          });
      }
    }, [t('config.save')]);

    // **The configuration is a page** ⇒ ⇒ ⇒ (its own address ⇒ ⇒ ⇒ and
    // nothing floats over anything ⇒ ⇒ ⇒).
    clear(wallRoot);
    wallRoot.className = 'wall is-settings';

    var card = el('div', { class: 'config-card' }, [
      el('div', { class: 'config-head' }, [
        el('h2', { class: 'config-title', text: website.name || website.domain || website.id }),
        el('button', {
          type: 'button',
          class: 'btn btn-sm',
          title: t('tv.back'),
          'aria-label': t('tv.back'),
          onclick: function () { closeConfig(); }
        }, ['\u2190 ' + t('shell.wall')])
      ]),
      el('div', { class: 'config-body' }, [
        el('section', { class: 'config-section' }, [
          el('h3', { class: 'config-heading', text: t('config.thisSite') }),
          el('div', { class: 'config-grid' }, [
            el('label', { class: 'config-field' }, [
              el('span', { text: t('config.name') }), nameInput
            ]),
            el('label', { class: 'config-field' }, [
              el('span', { text: t('config.domain') }), domainInput
            ]),
            el('label', { class: 'config-field' }, [
              el('span', { text: t('config.retention') }), retentionInput
            ]),
            el('label', { class: 'config-field' }, [
              el('span', { text: t('config.regionHeader') }), regionInput
            ])
          ])
        ]),
        el('section', { class: 'config-section' }, [
          el('h3', { class: 'config-heading', text: t('config.whatItKeeps') }),
          el('p', { class: 'config-note', text: t('config.switchHint') }),
          switchesBox
        ]),
        el('section', { class: 'config-section' }, [
          el('h3', { class: 'config-heading', text: t('org.of') }),
          el('p', { class: 'config-note', text: t('org.code.what') }),
          orgTransferRow(siteId)
        ]),
        el('section', { class: 'config-section' }, [
          el('h3', { class: 'config-heading', text: t('config.ownView') }),
          el('label', { class: 'config-field' }, [
            el('span', { text: t('config.window') }), rangeSelect
          ]),
          el('p', { class: 'config-note', text: t('config.panels') }),
          panelsBox
        ]),
        el('div', { class: 'config-foot' }, [status, save])
      ])
    ]);

    wallRoot.appendChild(card);
    configRoot = card;
  }

  /** Back to the wall. */
  function closeConfig() {
    configRoot = null;
    state.view = 'wall';
    writeHashState();
    renderWall();
  }

  /**
   * One switch: what it turns off, and the site's own choice.
   * @param {object} item  the switch, from the server
   * @param {object} settings  the site's settings
   * @returns {object}  the row and how to read it back
   */
  function switchRow(item, settings) {
    var value = settings[item.name];
    var control;
    var read;

    // **What the instance's default is** — the switch never says "the
    // default" without saying which one.
    var fallback = item.default === true ? 'on'
      : item.default === false ? 'off'
      : (item.default === null || item.default === undefined ? 'none' : item.default);

    if (item.kind === 'word') {
      var input = el('input', {
        type: 'text',
        class: 'field-input',
        value: typeof value === 'string' ? value : '',
        placeholder: "the instance's default (" + fallback + ")"
      });
      control = input;
      read = function () { return input.value.trim() || null; };
    } else {
      var select = el('select', { class: 'select' }, [
        el('option', { value: '', text: t('config.instanceDefault') + ' (' + fallback + ')' }),
        el('option', { value: 'on', text: t('config.on') }),
        el('option', { value: 'off', text: t('config.off') })
      ]);
      select.value = value === true ? 'on' : value === false ? 'off' : '';
      control = select;
      read = function () {
        return select.value === 'on' ? true : select.value === 'off' ? false : null;
      };
    }

    var words = switchWords(item.name);

    return {
      name: item.name,
      read: read,
      element: el('div', { class: 'config-switch' }, [
        el('div', { class: 'config-switch-text' }, [
          el('span', { class: 'config-switch-name', text: words ? words.label : item.name }),
          el('span', { class: 'config-switch-what', text: words ? words.what : item.what })
        ]),
        control
      ])
    };
  }

  /**
   * The settings the rows hold — only the ones the site says something
   * about, so the rest keeps following the instance.
   * @param {Array} rows
   * @returns {object}
   */
  function collectSettings(rows) {
    var settings = {};
    rows.forEach(function (row) {
      var value = row.read();
      if (value !== null) settings[row.name] = value;
    });
    return settings;
  }


  /**
   * The instance's own settings: **the defaults every website starts from**.
   *
   * The environment is where they start; what is set here is what the
   * collection path reads — from now on, and after a restart.
   */
  function openInstance() {
    closeConfig();
    state.view = 'settings';
    // **The instance's settings are the instance's** ⇒ ⇒ ⇒ (no website is
    // open on them ⇒ ⇒ ⇒ — so the bar does not say a website is open ⇒ ⇒
    // ⇒) ⇒ ⇒ ⇒.
    state.openSiteId = null;
    writeHashState();
    syncSide();

    var rows = [];
    var switchesBox = el('div', { class: 'config-switches' }, [
      el('p', { class: 'empty-hint', text: t('config.reading') })
    ]);

    var status = el('p', { class: 'config-status' });

    // **The debug mode** ⇒ ⇒ — the instance's own switch ⇒ ⇒ (it is not one
    // of the website switches ⇒ ⇒ — it belongs to the instance ⇒ ⇒).
    var debugSelect = el('select', { class: 'select' }, [
      el('option', { value: 'off', text: t('config.off') }),
      el('option', { value: 'on', text: t('config.on') })
    ]);
    var debugStatus = el('p', { class: 'config-status' });
    request('/api/debug').then(function (result) {
      debugSelect.value = result && result.enabled ? 'on' : 'off';
    }).catch(function () {});
    debugSelect.addEventListener('change', function () {
      debugStatus.textContent = t('config.saving');
      request('/api/debug', {
        method: 'PUT',
        body: { enabled: debugSelect.value === 'on' }
      }).then(function () {
        debugStatus.textContent = t('config.saved');
        state.debug = debugSelect.value === 'on';
        renderShell();
      }).catch(function (error) {
        debugStatus.textContent = errorMessage(error);
      });
    });
    var debugBox = el('div', { class: 'config-switches' }, [
      el('div', { class: 'config-switch' }, [
        el('div', { class: 'config-switch-text' }, [
          el('span', { class: 'config-switch-name', text: t('config.debugMode') }),
          el('span', { class: 'config-switch-what', text: t('config.debugWhat') })
        ]),
        debugSelect
      ])
    ]);

    // **The API keys** — the instance's own page, because a key is the
    // account's and not a website's.
    var keysBox = apiKeyBox();

    var load = function () {
      request('/api/switches').then(function (result) {
        clear(switchesBox);
        rows = [];
        var list = result && result.switches ? result.switches : [];
        list.forEach(function (item) {
          var row = instanceRow(item);
          rows.push(row);
          switchesBox.appendChild(row.element);
        });
      }).catch(function (error) {
        clear(switchesBox);
        switchesBox.appendChild(el('p', { class: 'empty-hint', text: errorMessage(error) }));
      });
    };

    load();

    var save = el('button', {
      type: 'button',
      class: 'btn btn-primary',
      onclick: function () {
        status.textContent = t('config.saving');
        request('/api/switches', { method: 'PUT', body: collectSettings(rows) })
          .then(function () {
            status.textContent = t('config.saved');
          })
          .catch(function (error) {
            status.textContent = errorMessage(error);
          });
      }
    }, [t('config.save')]);

    // **The defaults Umami has** — one click, for an instance that came from
    // Umami and wants to keep collecting the same thing.
    var umami = el('button', {
      type: 'button',
      class: 'btn',
      title: t('config.umami'),
      onclick: function () {
        status.textContent = 'Setting the defaults Umami has…';
        request('/api/switches', { method: 'PUT', body: UMAMI_DEFAULTS })
          .then(function () {
            status.textContent = t('shell.umamiDone');
            load();
          })
          .catch(function (error) {
            status.textContent = errorMessage(error);
          });
      }
    }, ['The defaults Umami has']);

    // **The configuration is a page** ⇒ ⇒ ⇒ (its own address ⇒ ⇒ ⇒ and
    // nothing floats over anything ⇒ ⇒ ⇒).
    clear(wallRoot);
    wallRoot.className = 'wall is-settings';

    var card = el('div', { class: 'config-card' }, [
      el('div', { class: 'config-head' }, [
        el('h2', { class: 'config-title', text: t('config.thisInstance') }),
        el('button', {
          type: 'button',
          class: 'btn btn-sm',
          title: t('tv.back'),
          'aria-label': t('tv.back'),
          onclick: function () { closeConfig(); }
        }, ['\u2190 ' + t('shell.wall')])
      ]),
      el('div', { class: 'config-body' }, [
        el('section', { class: 'config-section' }, [
          el('h3', { class: 'config-heading', text: t('config.instanceKeeps') }),
          el('p', { class: 'config-note', text: t('config.readingNote') }),
          switchesBox
        ]),
        el('div', { class: 'config-foot' }, [status, el('div', { class: 'config-buttons' }, [umami, save])]),
        el('section', { class: 'config-section' }, [
          el('h3', { class: 'config-heading', text: t('config.debugHeading') }),
          debugBox,
          debugStatus
        ]),
        el('section', { class: 'config-section' }, [
          el('h3', { class: 'config-heading', text: t('keys.title') }),
          keysBox
        ])
      ])
    ]);

    wallRoot.appendChild(card);
    configRoot = card;
  }

  /**
   * One of the instance's own defaults.
   * @param {object} item  the switch, from the server
   * @returns {object}  the row and how to read it back
   */
  function instanceRow(item) {
    var deployment = item.deployment;
    var current = item.default;
    // **Does the instance say something different from the deployment?**
    var differs = current !== deployment;

    // **The deployment may come as the word** ⇒ ⇒ — "on" and "off" are
    // words the deployment uses ⇒ ⇒ — so both the word and the boolean are
    // read here ⇒ ⇒ (otherwise the row says "the deployment's (on)" in
    // English on a Chinese screen ⇒ ⇒).
    var fallback = deployment === true || deployment === 'on' ? t('config.on')
      : deployment === false || deployment === 'off' ? t('config.off')
      : (deployment === null || deployment === undefined || deployment === '' ? t('config.none') : deployment);

    var control;
    var read;

    if (item.kind === 'word') {
      var input = el('input', {
        type: 'text',
        class: 'field-input',
        value: differs && current !== null && current !== undefined ? String(current) : '',
        placeholder: t('config.deployment') + ' (' + fallback + ')'
      });
      control = input;
      read = function () { return input.value.trim() || null; };
    } else {
      var select = el('select', { class: 'select' }, [
        el('option', { value: '', text: t('config.deployment') + ' (' + fallback + ')' }),
        el('option', { value: 'on', text: t('config.on') }),
        el('option', { value: 'off', text: t('config.off') })
      ]);
      select.value = differs ? (current ? 'on' : 'off') : '';
      control = select;
      read = function () {
        return select.value === 'on' ? true : select.value === 'off' ? false : null;
      };
    }

    var words = switchWords(item.name);

    return {
      name: item.name,
      read: read,
      element: el('div', { class: 'config-switch' }, [
        el('div', { class: 'config-switch-text' }, [
          el('span', { class: 'config-switch-name', text: words ? words.label : item.name }),
          el('span', { class: 'config-switch-what', text: words ? words.what : item.what })
        ]),
        control
      ])
    };
  }


  // --- the self-check --------------------------------------------------------

  /**
   * Ask the instance how it is.
   *
   * **The answer is the one a monitoring screen wants**: the room left on the
   * disk the data is on, the memory the process is holding against its
   * budget, how busy the machine is, and what the writer is doing — plus
   * **what is wrong**, in words.
   */
  function loadStatus() {
    trace('load the health');
    return request('/api/status')
      .then(function (status) {
        state.status = status || null;
        state.statusError = null;
        renderWarnings();
        return status;
      })
      .catch(function (error) {
        // **The failure is remembered** ⇒ ⇒ ⇒ (the gauges used to show a
        // dash with nothing beside it ⇒ ⇒ ⇒ — a screen that cannot read
        // the box has to say so ⇒ ⇒ ⇒, or the dash reads as "nothing
        // wrong" ⇒ ⇒ ⇒).
        state.status = null;
        state.statusError = errorMessage(error);
        renderWarnings();
        return null;
      });
  }

  /**
   * The warnings, at the top of the screen.
   *
   * **The disk warns while there is still room** — a disk that is full has
   * already stopped the instance.
   */
  function renderWarnings() {
    var warnings = (state.status && state.status.warnings) || [];

    Array.prototype.forEach.call(document.querySelectorAll('.warnings'), function (node) {
      node.parentNode.removeChild(node);
    });

    var lines = warnings.map(function (warning) {
      return el('p', { class: 'warning warning-' + warning.kind, text: warning.message });
    });

    // **The status that could not be read is a warning of its own** ⇒ ⇒ ⇒.
    if (state.statusError) {
      lines.unshift(el('p', { class: 'warning warning-status', text: t('health.cannotRead') + ' ' + state.statusError }));
    }

    if (!lines.length) return;

    var banner = el('div', { class: 'warnings' }, lines);

    var host = document.querySelector('.wall') || wallRoot;
    if (host) host.insertBefore(banner, host.firstChild);
  }

  /**
   * Open the self-check: **one screen, no scrolling** — the same shape as the
   * information screen, for the instance instead of a website.
   */
  function openStatus() {
    state.statusOpen = true;
    state.view = 'status';
    // **The health page is the instance's** ⇒ ⇒ ⇒ (so no website is open on
    // it ⇒ ⇒ ⇒ — and the bar said a website was open ⇒ ⇒ ⇒, and the address
    // carried it ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    state.openSiteId = null;
    writeHashState();
    syncSide();
    syncTitle();
    renderStatus();
    loadStatus().then(renderStatus);

    // **The bar on the left lists the websites** ⇒ ⇒ ⇒ (it is the place they
    // are collected ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — **and every page needs them** ⇒ ⇒ ⇒ (the
    // health page did not ask for them ⇒ ⇒ ⇒ — so its bar was empty ⇒ ⇒ ⇒)
    // ⇒ ⇒ ⇒.
    if (!state.websites.length) {
      request('/api/websites').then(function (websites) {
        state.websites = Array.isArray(websites) ? websites : [];
        renderShell();
      }).catch(function () {
        /* the list stays empty */
      });
    }
  }

  /** Close the self-check. */
  function closeStatus() {
    state.statusOpen = false;
    state.view = 'wall';
    writeHashState();
    renderWall();
  }

  /**
   * The self-check screen.
   */
  function renderStatus() {
    if (!wallRoot) return;
    clear(wallRoot);
    wallRoot.className = 'wall is-status';

    // **The health page has no settings of its own** ⇒ ⇒ ⇒ (so it carries
    // none beside its name ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    setHeader({});

    var status = state.status || {};
    var disk = status.disk || {};
    var memory = status.memory || {};
    var load = status.load || {};
    var writer = status.writer || {};

    wallRoot.appendChild(el('div', { class: 'status-head' }, [
      // **The head is one line** ⇒ ⇒ ⇒ (the title, the answer and what the
      // page is about were three lines of their own ⇒ ⇒ ⇒ — and the room
      // they took was the room the machine's numbers needed ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
      // **The name of the page is in the bar above** ⇒ ⇒ ⇒ (it was here as
      // well ⇒ ⇒ ⇒ — so the screen said "Health" twice ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
      el('div', { class: 'status-lead' }, [
        // **The page concludes** ⇒ ⇒ ⇒ (it describes the machine ⇒ ⇒ ⇒ —
        // and the reader came to know whether it is all right ⇒ ⇒ ⇒, so the
        // answer is at the top ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
        el('p', { class: 'verdict', id: 'sumimi-verdict' }),
        el('p', { class: 'wall-sub', text: t('health.subtitle') })
      ]),
      el('div', { class: 'tv-tools' }, [
        el('span', { class: 'clock', id: 'sumimi-clock', text: '--:--:--' }),
        el('button', {
          type: 'button',
          class: 'btn btn-sm',
          title: t('tv.back'),
          'aria-label': t('tv.back'),
          onclick: function () { closeStatus(); }
        }, ['\u2190 ' + t('shell.wall')])
      ])
    ]));

    var warnings = status.warnings || [];
    if (warnings.length || state.statusError) {
      wallRoot.appendChild(el('div', { class: 'warnings' }, warnings.map(function (warning) {
        return el('p', { class: 'warning warning-' + warning.kind, text: warning.message });
      }).concat(state.statusError ? [
        el('p', { class: 'warning warning-status', text: t('health.cannotRead') + ' ' + state.statusError })
      ] : [])));
    }

    // **The three gauges** — the disk, the memory, the machine.
    //
    // **They are painted, not built** ⇒ ⇒ ⇒ (the refresh used to rebuild the
    // whole screen every thirty seconds ⇒ ⇒ ⇒ — and a wall that flickers is
    // a wall nobody reads ⇒ ⇒ ⇒).
    wallRoot.appendChild(el('div', { class: 'gauges' }, [
      gauge(t('health.disk'), '—', null, '', false, 'sumimi-gauge-disk'),
      gauge(t('health.memory'), '—', null, '', false, 'sumimi-gauge-memory'),
      gauge(t('health.busy'), '—', null, '', false, 'sumimi-gauge-load')
    ]));

    // **The writer** — the queue, the drops, the writes.
    wallRoot.appendChild(el('div', { class: 'status-row' }, [
      el('div', { class: 'status-card' }, [
        el('p', { class: 'tv-label', text: t('health.writer') }),
        el('p', { class: 'status-line' }, [
          el('span', { class: 'status-key', text: t('health.waiting') }),
          el('span', { class: 'status-value', id: 'sumimi-writer-queued' })
        ]),
        el('p', { class: 'status-line' }, [
          el('span', { class: 'status-key', text: t('health.dropped') }),
          el('span', { class: 'status-value', id: 'sumimi-writer-dropped' })
        ]),
        el('p', { class: 'status-line' }, [
          el('span', { class: 'status-key', text: t('health.droppedInPeriod') }),
          el('span', { class: 'status-value', id: 'sumimi-writer-dropped-period' })
        ]),
        el('p', { class: 'status-line' }, [
          el('span', { class: 'status-key', text: t('health.batches') }),
          el('span', { class: 'status-value', id: 'sumimi-writer-batches' })
        ]),
        el('p', { class: 'status-line' }, [
          el('span', { class: 'status-key', text: t('health.slowest1') }),
          el('span', { class: 'status-value', id: 'sumimi-writer-p99' })
        ]),
        el('p', { class: 'status-note', text: t('health.writerNote') })
      ]),
      el('div', { class: 'status-card status-chart' }, [
        // **The window is the reader's** ⇒ ⇒ (the samples for a month are in
        // the table ⇒ ⇒ — so the page says which window it shows ⇒ ⇒, and
        // offers the others ⇒ ⇒).
        el('div', { class: 'status-chart-head' }, [
          el('p', { class: 'tv-label' }, [
            el('span', { text: t('health.window' + healthRange().id) }),
            // **How much of it there is** ⇒ ⇒ ⇒ (the instance started two
            // days ago ⇒ ⇒ ⇒ — and the tab said thirty days ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
            el('span', { class: 'card-note', id: 'sumimi-status-span' })
          ]),
          el('div', { class: 'range-tabs' }, HEALTH_RANGES.map(function (range) {
            return el('button', {
              type: 'button',
              class: 'btn btn-sm' + (range.id === state.statusRange ? ' is-active' : ''),
              'aria-pressed': range.id === state.statusRange ? 'true' : 'false',
              onclick: function () {
                if (state.statusRange === range.id) return;
                state.statusRange = range.id;
                renderStatus();
              }
            }, [t('health.range' + range.id)]);
          }))
        ]),
        el('div', { class: 'chart-wrap health-chart-wrap', id: 'sumimi-status-chart' }),
        // **The legend names the four curves** ⇒ ⇒ (two wings, two curves
        // each ⇒ ⇒ — and the legend says which is which ⇒ ⇒) ⇒ ⇒.
        el('div', { class: 'health-legend' }, [
          el('span', { class: 'health-legend-item is-queue' }, [
            el('i'), el('span', { text: t('health.axisQueue') })
          ]),
          el('span', { class: 'health-legend-item is-load' }, [
            el('i'), el('span', { text: t('health.axisLoad') })
          ]),
          el('span', { class: 'health-legend-item is-disk' }, [
            el('i'), el('span', { text: t('health.axisDisk') })
          ]),
          el('span', { class: 'health-legend-item is-memory' }, [
            el('i'), el('span', { text: t('health.axisMemory') })
          ]),
          el('span', { class: 'health-legend-note', text: t('health.threshold') })
        ])
      ])
    ]));

    // **How much space each website takes** ⇒ ⇒ (the hot file and the cold
    // shards ⇒ ⇒) ⇒ ⇒ — the number the owner is billed against ⇒ ⇒.
    var sizes = (status.sites || []).slice().sort(function (a, b) {
      // **Biggest first** ⇒ ⇒ ⇒ (the order a reader expects of a list of
      // sizes ⇒ ⇒ ⇒ — and the order the ids came in was the order of the
      // ids ⇒ ⇒ ⇒, which is no order at all ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
      return (b.total || 0) - (a.total || 0);
    });
    if (sizes.length) {
      wallRoot.appendChild(spaceChart(sizes, status.disk || {}));
    }

    paintStatus();
    drawSamples();
  }

  /**
   * The uptime — **the servers that are watched.**
   *
   * **It is a category of its own** ⇒ ⇒ ⇒ (what is watched is a server ⇒
   * ⇒ ⇒ — not a website ⇒ ⇒ ⇒ — and the websites have their own question ⇒
   * ⇒ ⇒) ⇒ ⇒ ⇒.
   */
  /** The telemetry page — the resources, the logs and the metrics. */
  function openOtel() {
    state.view = 'otel';
    state.openSiteId = null;
    writeHashState();
    syncTitle();
    renderOtel();
    // **The data is asked for** ⇒ ⇒ — the page is drawn before the server has
    // answered anything ⇒ ⇒ ⇒ (the same way the uptime's is ⇒ ⇒).
    loadOtel();
    scheduleRefresh();
  }


  /**
   * **The targets** — what we observe. The uptime is about them, and about
   * nothing else: the workspace that will group them with the website logs
   * and the agent is a later thing.
   */

  /** The uptime page — the list, and the way to add one. */

  /**
   * **The monitor's own page** — its shape, its settings, its addresses, its
   * recent checks, and what can be done to it.
   *
   * **Kuma's monitor page, in our words** (the monitor's own knobs, the
   * addresses it watches, the recent heartbeats with the reason, and the
   * actions).
   */

  /** **The rules of a target**, as the form wants them. */

  /** **The word of a state.** */

  /** **Say what went wrong.** */

  /** **The target with that id** — the page's own. */

  /**
   * **The kinds of monitor we can ask** — the server's own list.
   *
   * **The list comes from the server** ⇒ ⇒ ⇒ (the page cannot promise a probe
   * that does not exist ⇒ ⇒ ⇒) ⇒ ⇒ ⇒, and the fallback is what the server
   * had before the list was sent ⇒ ⇒ ⇒.
   */

  /**
   * **The list of kinds in the form** — the server's list, once it is here.
   */

  /**
   * **The head** — the counts, the way Kuma's dashboard says them.
   *
   * **The numbers are the state of the whole** ⇒ ⇒ — how many are watched
   * ⇒ ⇒, how many answer ⇒ ⇒, how many do not ⇒ ⇒.
   */

  /**
   * **The counts** — how many are watched, and how they answer.
   *
   * **They are counted when the answers arrive** ⇒ ⇒ — the page is drawn
   * before the servers have answered anything ⇒ ⇒, so counting at that
   * moment would say zero ⇒ ⇒ ⇒.
   */

  /** **The state of one monitor** — the server's own word for it. */

  /**
   * **The filter** — the state, and the tag.
   *
   * **The tags are the groups a reader filters by** ⇒ ⇒ — Kuma's tags ⇒ ⇒.
   */

  /** **The tags of one monitor.** */

  // --- the telemetry page ---------------------------------------------------
  //
  // **A page of its own** ⇒ ⇒ — the way the uptime has its own ⇒ ⇒ — and it
  // is read the way a dashboard is read ⇒ ⇒: **one number leads** ⇒ ⇒, **the
  // decomposition is a list** ⇒ ⇒, and **the status is a colour** ⇒ ⇒ ⇒.

  /**
   * **The severity bands** — OpenTelemetry's own numbering.
   *
   * **TRACE 1-4 · DEBUG 5-8 · INFO 9-12 · WARN 13-16 · ERROR 17-20 · FATAL
   * 21-24** ⇒ ⇒ ⇒ — and **an error is seventeen or more** ⇒ ⇒ ⇒.
   */
  var OTEL_BANDS = [
    { key: 'fatal', min: 21, max: 24 },
    { key: 'error', min: 17, max: 20 },
    { key: 'warn', min: 13, max: 16 },
    { key: 'info', min: 9, max: 12 },
    { key: 'debug', min: 5, max: 8 },
    { key: 'trace', min: 1, max: 4 }
  ];

  /** **How many log records the list shows at once.** */
  var OTEL_LOG_LIMIT = 200;

  /** **The search's own timer** ⇒ ⇒ — the list waits before it asks again. */
  var otelSearchTimer = null;
  var otelFullTextTimer = null;
  var otelTailTimer = null;
  var otelFilterTimer = null;

  /**
   * **Where the list is scrolled to** ⇒ ⇒ — it is kept across the repaints
   * ⇒ ⇒ (the list is drawn again every thirty seconds ⇒ ⇒ — and a reader
   * who is reading should not be sent back to the top ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   */
  var otelLogScroll = 0;

  /** **The list goes back to the top** ⇒ ⇒ — the filters changed ⇒ ⇒ ⇒. */
  var otelLogScrollReset = false;

  /**
   * **The fixture** — the server's shapes in miniature.
   *
   * **It is used only when a request fails** ⇒ ⇒ — the endpoints may not be
   * there yet ⇒ ⇒ — so the page is never blank ⇒ ⇒ ⇒.
   *
   * **To turn it off** ⇒ ⇒ ⇒ ⇒: set `OTEL_FIXTURE_ENABLED` to `false` ⇒ ⇒.
   */
  var OTEL_FIXTURE_ENABLED = false;

  /**
   * The telemetry page — **the wall's own page for the telemetry.**
   *
   * ⇒ ⇒ **Two columns, and the page does not scroll** ⇒ ⇒ — the services on
   * the left ⇒ ⇒ (narrow, their own list) and the work on the right ⇒ ⇒
   * (the logs, which are the page's reason to exist) ⇒ ⇒ ⇒.
   */
  function renderOtel() {
    if (!wallRoot) return;
    clear(wallRoot);
    wallRoot.className = 'wall is-otel';

    var body = el('div', { class: 'page-body' });
    wallRoot.appendChild(body);
    var inner = el('div', { class: 'page-body-inner' });
    body.appendChild(inner);

    // **The head** — the title, and the four numbers that lead.
    inner.appendChild(otelHead());

    // **The two columns** ⇒ ⇒ — the services on the left, the work on the
    // right ⇒ ⇒ ⇒.
    var main = el('div', { class: 'otel-main' });
    inner.appendChild(main);

    // — the left: the services —
    var side = el('aside', { class: 'otel-side' });
    side.appendChild(el('div', { class: 'otel-side-head' }, [
      el('h3', { class: 'otel-side-title', id: 'sumimi-otel-service-count', text: '' })
    ]));
    side.appendChild(el('div', { class: 'otel-services', id: 'sumimi-otel-services' }));
    main.appendChild(side);

    // — the right: the shape of the window, the two panes —
    var col = el('section', { class: 'otel-col' });
    // **The shape of the window** ⇒ ⇒ — a thin band at the top of the major
    // column ⇒ ⇒ (it is the wall's headline ⇒ ⇒ — but it must not push the
    // log list down ⇒ ⇒ ⇒).
    col.appendChild(el('div', { class: 'otel-shape', id: 'sumimi-otel-shape' }));
    col.appendChild(otelTabs());
    // **The logs** — the newest of them, and the cursor to the next page.
    var logPane = el('div', { class: 'otel-pane', id: 'sumimi-otel-pane-logs' });
    logPane.appendChild(otelFilters());
    // **The full text's hits** ⇒ ⇒ — the rows the words found ⇒ ⇒ — and the
    // ⇒ ⇒ moment the index that found them was built ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    logPane.appendChild(el('div', { class: 'otel-hits', id: 'sumimi-otel-hits' }));
    // **The searches the reader kept** ⇒ ⇒ — the favourites first ⇒ ⇒ ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    logPane.appendChild(el('div', { class: 'otel-saved', id: 'sumimi-otel-saved' }));
    // **The facet** ⇒ ⇒ — the values of one attribute, and their counts ⇒ ⇒
    // ⇒ — and the comparison with the window before ⇒ ⇒ ⇒.
    logPane.appendChild(otelFacetPanel());
    logPane.appendChild(el('div', { class: 'otel-trace', id: 'sumimi-otel-trace' }));
    // **The waterfall** ⇒ ⇒ — the chain as it happened ⇒ ⇒ — under the
    // ⇒ ⇒ facts of the chain ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    logPane.appendChild(el('div', { class: 'otel-waterfall-host', id: 'sumimi-otel-waterfall' }));
    logPane.appendChild(el('div', { class: 'otel-logs', id: 'sumimi-otel-logs' }));
    // **The foot of the list** ⇒ ⇒ — what it is showing, and the cursor ⇒ ⇒
    // (both of them stay on the screen ⇒ ⇒ — the list scrolls, they do not
    // ⇒ ⇒ ⇒).
    logPane.appendChild(el('div', { class: 'otel-logs-foot', id: 'sumimi-otel-logs-foot' }));
    col.appendChild(logPane);
    // **The panel** ⇒ ⇒ — the row's own detail ⇒ ⇒ — on the right ⇒ ⇒ ⇒.
    var panel = el('aside', { class: 'otel-panel', id: 'sumimi-otel-panel' });
    col.appendChild(panel);
    // **The metrics** — the names, and the one that is drawn.
    var metricPane = el('div', { class: 'otel-pane', id: 'sumimi-otel-pane-metrics' });
    metricPane.appendChild(el('div', { class: 'otel-metrics', id: 'sumimi-otel-metrics' }));
    col.appendChild(metricPane);
    // **The chains** — the trace search ⇒ ⇒ — and they are a tab and not a
    // section ⇒ ⇒ (a third block under the list would push it down) ⇒ ⇒ ⇒.
    var tracePane = el('div', { class: 'otel-pane', id: 'sumimi-otel-pane-traces' });
    tracePane.appendChild(el('div', { class: 'otel-traces', id: 'sumimi-otel-traces' }));
    col.appendChild(tracePane);
    main.appendChild(col);

    paintOtel();
  }

  /**
   * **The two panes** — the logs and the metrics, one at a time.
   *
   * **The metrics are a tab and not a section** ⇒ ⇒ — the logs are the
   * page's reason to exist ⇒ ⇒ ⇒ (a third block under the list would push
   * it down again ⇒ ⇒ ⇒ — the thing the owner complained about) ⇒ ⇒ ⇒.
   */
  /**
   * **The facet** — the values of one attribute, and their counts.
   *
   * ⇒ ⇒ **The attribute is the reader's choice** ⇒ ⇒ — and the list is the
   * white list the server gives ⇒ ⇒ ⇒ — because only those may be grouped
   * by ⇒ ⇒ ⇒.
   */
  function otelFacetPanel() {
    // **The search of the tree** ⇒ ⇒ — the attributes are many ⇒ ⇒ ⇒ and
    // ⇒ ⇒ the reader knows the one they want ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var search = el('input', {
      type: 'search',
      class: 'field-input otel-facet-search',
      id: 'sumimi-otel-facet-search',
      placeholder: t('otel.facetSearch'),
      'aria-label': t('otel.facetSearch')
    });
    search.addEventListener('input', function () {
      state.otelFacetSearch = search.value;
      paintOtelFacet();
    });

    var compare = el('button', {
      type: 'button',
      class: 'btn btn-ghost btn-sm otel-compare',
      text: t('otel.compare'),
      onclick: function () { loadOtelCompare(); }
    });

    return el('div', { class: 'otel-facet', id: 'sumimi-otel-facet' }, [
      el('div', { class: 'otel-facet-head' }, [
        el('span', { class: 'otel-filter-label', text: t('otel.facet') }),
        search,
        compare
      ]),
      el('div', { class: 'otel-facet-tree', id: 'sumimi-otel-facet-tree' }),
      el('div', { class: 'otel-facet-values', id: 'sumimi-otel-facet-values' })
    ]);
  }

  /**
   * **One column on or off** ⇒ ⇒ — and the list is drawn again ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelColumn(name, on) {
    state.otelColumns[name] = on;
    writeHashState();
    paintOtelLogs();
  }

  /**
   * **The keys** ⇒ ⇒ — the ones that move the reader around ⇒ ⇒ — and the
   * ⇒ ⇒ command palette ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **The reader who is typing is left alone** ⇒ ⇒ — the keys are for
   * ⇒ ⇒ the page, not for the box ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelKeys() {
    document.addEventListener('keydown', function (event) {
      var tag = event.target && event.target.tagName ? event.target.tagName.toLowerCase() : '';
      var typing = tag === 'input' || tag === 'textarea' || tag === 'select';
      // **The palette** ⇒ ⇒ — ⌘K ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      if ((event.metaKey || event.ctrlKey) && (event.key === 'k' || event.key === 'K')) {
        event.preventDefault();
        otelPalette();
        return;
      }
      if (typing) return;
      if (event.key === '/') {
        event.preventDefault();
        var box = document.getElementById('sumimi-otel-fulltext');
        if (box) box.focus();
        return;
      }
      if (event.key === 'd') {
        event.preventDefault();
        var summary = document.querySelector('.range-menu summary');
        if (summary) summary.click();
        return;
      }
      if (event.key === 'j' || event.key === 'k') {
        event.preventDefault();
        otelMove(event.key === 'j' ? 1 : -1);
      }
    });
  }

  /**
   * **The selection moves** ⇒ ⇒ — the rows of the list ⇒ ⇒ — and the one it
   * ⇒ ⇒ lands on opens its panel ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelMove(step) {
    var rows = document.querySelectorAll('.otel-log');
    if (!rows.length) return;
    var index = state.otelSelected || 0;
    index = Math.max(0, Math.min(rows.length - 1, index + step));
    state.otelSelected = index;
    var row = rows[index];
    if (!row) return;
    row.scrollIntoView({ block: 'nearest' });
    var key = row.getAttribute('data-key');
    if (key) {
      state.otelDetail = { kind: 'log', key: key };
      paintOtelPanel();
    }
  }

  /**
   * **The palette** ⇒ ⇒ — the things the reader can do ⇒ ⇒ — typed into ⇒
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelPalette() {
    var old = document.getElementById('sumimi-otel-palette');
    if (old) { old.remove(); return; }
    var actions = [];
    ['logs', 'metrics', 'traces'].forEach(function (name) {
      actions.push({ label: t('otel.tab' + name.charAt(0).toUpperCase() + name.slice(1)), run: function () { otelSetPanel(name); } });
    });
    actions.push({
      label: t('otel.fullTextPlaceholder'),
      run: function () {
        var box = document.getElementById('sumimi-otel-fulltext');
        if (box) box.focus();
      }
    });
    (state.otelFacet.attributes || []).forEach(function (name) {
      actions.push({
        label: name,
        run: function () {
          state.otelFacet.attribute = name;
          state.otelCompare = null;
          writeHashState();
          loadOtelFacet();
        }
      });
    });

    var list = el('div', { class: 'otel-palette-list' });
    var box = el('input', {
      type: 'search',
      class: 'field-input otel-palette-input',
      id: 'sumimi-otel-palette-input',
      placeholder: t('otel.palette'),
      'aria-label': t('otel.palette')
    });
    var draw = function (text) {
      clear(list);
      var wanted = (text || '').trim().toLowerCase();
      actions.filter(function (action) {
        return !wanted || action.label.toLowerCase().indexOf(wanted) >= 0;
      }).slice(0, 12).forEach(function (action) {
        list.appendChild(el('button', {
          type: 'button',
          class: 'otel-palette-item',
          text: action.label,
          onclick: function () {
            host.remove();
            action.run();
          }
        }));
      });
    };
    box.addEventListener('input', function () { draw(box.value); });
    var host = el('div', { class: 'otel-palette', id: 'sumimi-otel-palette' }, [
      el('div', { class: 'otel-palette-box' }, [box, list])
    ]);
    host.addEventListener('click', function (event) {
      if (event.target === host) host.remove();
    });
    document.body.appendChild(host);
    draw('');
    box.focus();
  }

  /**
   * **The tree of the attributes** ⇒ ⇒ — the ones that carry values ⇒ ⇒ —
   * grouped by their prefix ⇒ ⇒ ⇒ — and the one that is chosen is open ⇒
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function paintOtelFacetTree() {
    var host = document.getElementById('sumimi-otel-facet-tree');
    if (!host) return;
    clear(host);
    var attributes = (state.otelFacet.attributes || []).slice();
    var wanted = (state.otelFacetSearch || '').trim().toLowerCase();
    if (wanted) {
      attributes = attributes.filter(function (name) {
        return name.toLowerCase().indexOf(wanted) >= 0;
      });
    }
    if (!attributes.length) {
      host.appendChild(el('div', { class: 'otel-facet-empty', text: t('otel.facetEmpty') }));
      return;
    }
    // **The prefixes are the groups** ⇒ ⇒ — `http.route` belongs to `http` ⇒
    // ⇒ ⇒ — and the tree is the groups and their leaves ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var groups = {};
    attributes.forEach(function (name) {
      var dot = name.indexOf('.');
      var group = dot > 0 ? name.slice(0, dot) : '·';
      if (!groups[group]) groups[group] = [];
      groups[group].push(name);
    });
    Object.keys(groups).sort().forEach(function (group) {
      var box = el('div', { class: 'otel-facet-group' });
      box.appendChild(el('span', { class: 'otel-facet-group-name', text: group }));
      groups[group].sort().forEach(function (name) {
        var on = name === state.otelFacet.attribute;
        box.appendChild(el('button', {
          type: 'button',
          class: 'otel-facet-leaf' + (on ? ' is-on' : ''),
          text: name,
          onclick: function () {
            state.otelFacet.attribute = name;
            state.otelCompare = null;
            writeHashState();
            loadOtelFacet();
          }
        }));
      });
      host.appendChild(box);
    });
  }

  function otelTabs() {
    var tabs = el('div', { class: 'otel-tabs', role: 'tablist' });
    [['logs', 'otel.tabLogs', 'otel.logs'], ['metrics', 'otel.tabMetrics', 'otel.metrics'],
     ['traces', 'otel.tabTraces', 'otel.traces']]
      .forEach(function (pair) {
        tabs.appendChild(el('button', {
          type: 'button',
          class: 'otel-tab is-' + pair[0],
          role: 'tab',
          id: 'sumimi-otel-tab-' + pair[0],
          'aria-controls': 'sumimi-otel-pane-' + pair[0],
          'aria-selected': 'false',
          title: t(pair[2]),
          text: t(pair[1]),
          onclick: function () { otelSetPanel(pair[0]); }
        }));
      });
    return tabs;
  }

  /**
   * **Open one of the two panes** ⇒ ⇒ — and say which one it is in the
   * address ⇒ ⇒ (a view can be shared ⇒ ⇒ ⇒).
   */
  function otelSetPanel(name) {
    state.otelPanel = (name === 'metrics' || name === 'traces') ? name : 'logs';
    writeHashState();
    otelSyncPanes();
    // **The curve is drawn in the box it is given** ⇒ ⇒ — and the box only
    // has a size once the pane is open ⇒ ⇒ ⇒.
    if (state.otelPanel === 'metrics') paintOtelMetrics();
  }

  /** **Which pane is open** ⇒ ⇒ — the tabs and the panes agree. */
  function otelSyncPanes() {
    var panel = state.otelPanel === 'metrics' ? 'metrics' :
      (state.otelPanel === 'traces' ? 'traces' : 'logs');
    ['logs', 'metrics', 'traces'].forEach(function (name) {
      var pane = document.getElementById('sumimi-otel-pane-' + name);
      if (pane) pane.classList.toggle('is-on', name === panel);
      var tab = document.getElementById('sumimi-otel-tab-' + name);
      if (!tab) return;
      var on = name === panel;
      tab.classList.toggle('is-on', on);
      tab.setAttribute('aria-selected', on ? 'true' : 'false');
    });
  }

  /**
   * **The head** — the title, and the four numbers that lead.
   */
  function otelHead() {
    return el('div', { class: 'otel-head-block' }, [
      el('div', { class: 'otel-head-text' }, [
        el('h2', { class: 'otel-title', text: t('otel.title') }),
        el('p', { class: 'wall-sub', text: t('otel.subtitle') })
      ]),
      el('div', { class: 'otel-tiles', id: 'sumimi-otel-tiles' })
    ]);
  }

  /**
   * **The filters** — the severities, the service and the text.
   *
   * **The search box keeps its own text** ⇒ ⇒ — the list waits a moment
   * before it asks the server again ⇒ ⇒ — and the caret is never taken away
   * from the reader ⇒ ⇒ ⇒.
   */
  function otelFilters() {
    var chips = el('div', { class: 'otel-sev-chips', id: 'sumimi-otel-chips' });

    var search = el('input', {
      type: 'search',
      class: 'field-input otel-search',
      id: 'sumimi-otel-search',
      value: state.otelSearch,
      placeholder: t('otel.searchPlaceholder'),
      'aria-label': t('otel.searchPlaceholder')
    });
    search.addEventListener('input', function () {
      state.otelSearch = search.value;
      if (otelSearchTimer) window.clearTimeout(otelSearchTimer);
      otelSearchTimer = window.setTimeout(function () {
        writeHashState();
        loadOtelLogs(true);
      }, 350);
    });

    // **The full text** ⇒ ⇒ — the words of the rows, wherever they are ⇒ ⇒
    // ⇒ — and it is the index that answers it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var fullText = el('input', {
      type: 'search',
      class: 'field-input otel-search',
      id: 'sumimi-otel-fulltext',
      value: state.otelFullText,
      placeholder: t('otel.fullTextPlaceholder'),
      'aria-label': t('otel.fullTextPlaceholder')
    });
    fullText.addEventListener('input', function () {
      state.otelFullText = fullText.value;
      if (otelFullTextTimer) window.clearTimeout(otelFullTextTimer);
      otelFullTextTimer = window.setTimeout(function () {
        loadOtelFullText();
      }, 400);
    });

    // **The reader's own conditions** ⇒ ⇒ — the filter's own language ⇒ ⇒
    // ⇒ — and it is the same box the search is in ⇒ ⇒ ⇒ (one place to say
    // what the reader wants) ⇒ ⇒ ⇒.
    var filter = el('input', {
      type: 'search',
      class: 'field-input otel-search',
      id: 'sumimi-otel-filter',
      value: state.otelFilter,
      placeholder: t('otel.filterPlaceholder'),
      'aria-label': t('otel.filterPlaceholder')
    });
    filter.addEventListener('input', function () {
      state.otelFilter = filter.value;
      if (otelFilterTimer) window.clearTimeout(otelFilterTimer);
      otelFilterTimer = window.setTimeout(function () {
        writeHashState();
        loadOtelLogs(true);
        loadOtelFacet();
      }, 400);
    });

    // **The searches the reader kept** ⇒ ⇒ — the name of the new one ⇒ ⇒
    // ⇒ ⇒ ⇒ — and the button that keeps it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var savedName = el('input', {
      type: 'text',
      class: 'field-input otel-saved-name',
      id: 'sumimi-otel-saved-name',
      value: state.otelSavedName,
      placeholder: t('otel.savedName'),
      'aria-label': t('otel.savedName')
    });
    savedName.addEventListener('input', function () {
      state.otelSavedName = savedName.value;
    });
    savedName.addEventListener('keydown', function (event) {
      if (event.key !== 'Enter') return;
      event.preventDefault();
      otelSaveSearch();
    });
    var save = el('button', {
      type: 'button',
      class: 'btn btn-sm otel-save',
      text: t('otel.saveSearch'),
      onclick: function () { otelSaveSearch(); }
    });

    // **The tail** ⇒ ⇒ — the newest rows as they come ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var tail = el('button', {
      type: 'button',
      id: 'sumimi-otel-tail',
      class: 'btn btn-ghost btn-sm otel-tail' + (state.otelTail ? ' is-on' : ''),
      text: t('otel.tail'),
      title: t('otel.tailHint'),
      onclick: function () { otelTail(!state.otelTail); }
    });

    // **The zone** ⇒ ⇒ — the times are the reader's ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var zone = el('select', {
      class: 'field-input otel-zone',
      id: 'sumimi-otel-zone',
      'aria-label': t('otel.zone')
    });
    [['utc', 'UTC'], ['local', t('otel.zoneLocal')], ['480', 'UTC+08:00'], ['-300', 'UTC-05:00']]
      .forEach(function (pair) {
        zone.appendChild(el('option', { value: pair[0], text: pair[1] }));
      });
    zone.value = state.otelTimezone;
    zone.addEventListener('change', function () {
      state.otelTimezone = zone.value;
      writeHashState();
      paintOtelLogs();
      paintOtelPanel();
    });

    // **The columns** ⇒ ⇒ — what the list shows ⇒ ⇒ — and the noise that is
    // ⇒ ⇒ hidden ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var columns = el('details', { class: 'otel-columns-menu' }, [
      el('summary', { class: 'btn btn-ghost btn-sm otel-columns', title: t('otel.columnsHint') }, [
        el('span', { text: t('otel.columns') })
      ]),
      el('div', { class: 'otel-columns-box' }, [
        el('label', { class: 'otel-column-option' }, [
          el('input', {
            type: 'checkbox',
            checked: state.otelColumns.time ? 'checked' : null,
            onchange: function (event) { otelColumn('time', event.target.checked); }
          }),
          el('span', { text: t('otel.time') })
        ]),
        el('label', { class: 'otel-column-option' }, [
          el('input', {
            type: 'checkbox',
            checked: state.otelColumns.severity ? 'checked' : null,
            onchange: function (event) { otelColumn('severity', event.target.checked); }
          }),
          el('span', { text: t('otel.severity') })
        ]),
        el('label', { class: 'otel-column-option' }, [
          el('input', {
            type: 'checkbox',
            checked: state.otelColumns.service ? 'checked' : null,
            onchange: function (event) { otelColumn('service', event.target.checked); }
          }),
          el('span', { text: t('otel.service') })
        ]),
        el('label', { class: 'otel-column-option' }, [
          el('input', {
            type: 'checkbox',
            checked: state.otelColumns.body ? 'checked' : null,
            onchange: function (event) { otelColumn('body', event.target.checked); }
          }),
          el('span', { text: 'body' })
        ])
      ])
    ]);
    var denoise = el('button', {
      type: 'button',
      class: 'btn btn-ghost btn-sm otel-denoise' + (state.otelDenoise ? ' is-on' : ''),
      text: t('otel.denoise'),
      title: t('otel.denoiseHint'),
      onclick: function () {
        state.otelDenoise = !state.otelDenoise;
        writeHashState();
        paintOtelLogs();
        paintOtelFilters();
      }
    });

    var clear = el('button', {
      type: 'button',
      class: 'btn btn-ghost btn-sm otel-clear',
      text: t('otel.clearFilters'),
      onclick: function () { otelClearFilters(); }
    });

    // **The service is not a dropdown here** ⇒ ⇒ — it is the list on the
    // left ⇒ ⇒ (a second way to say the same thing is the redundancy the
    // owner asked to lose ⇒ ⇒ ⇒).
    return el('div', { class: 'otel-filters' }, [
      el('div', { class: 'otel-filter-group' }, [
        el('span', { class: 'otel-filter-label', text: t('otel.filterSeverity') }),
        chips
      ]),
      el('div', { class: 'otel-filter-group' }, [search]),
      el('div', { class: 'otel-filter-group' }, [filter]),
      el('div', { class: 'otel-filter-group' }, [fullText]),
      el('div', { class: 'otel-filter-group' }, [tail, zone, columns, denoise]),
      el('div', { class: 'otel-filter-group' }, [savedName, save]),
      clear
    ]);
  }

  /** Draw everything the page shows — **the data is already in the state.** */
  function paintOtel() {
    if (!state.otelKeysWired) {
      state.otelKeysWired = true;
      otelKeys();
    }
    paintOtelPanel();
    paintOtelTiles();
    paintOtelShape();
    paintOtelFilters();
    paintOtelFacet();
    paintOtelServices();
    otelTraceHeader();
    paintOtelLogs();
    paintOtelMetrics();
    paintOtelTraces();
    otelSyncPanes();
  }

  /**
   * **The facet** — the values of one attribute, and their counts.
   *
   * ⇒ ⇒ **The change is beside the count** ⇒ ⇒ — when the comparison is on
   * ⇒ ⇒ ⇒ — and the biggest rise is first ⇒ ⇒ ⇒.
   */
  function paintOtelFacet() {
    paintOtelFacetTree();
    var host = document.getElementById('sumimi-otel-facet-values');
    if (!host) return;
    clear(host);
    var values = state.otelFacet.values || [];
    var changes = {};
    (state.otelCompare || []).forEach(function (row) {
      changes[row.value] = row.change;
    });
    if (!values.length) {
      host.appendChild(el('div', { class: 'otel-facet-empty', text: t('otel.facetEmpty') }));
      return;
    }
    values.forEach(function (value) {
      var change = changes[value.value];
      var row = el('button', {
        type: 'button',
        class: 'otel-facet-value',
        title: t('otel.facetUse'),
        onclick: function () { otelFilterBy(value.value); }
      });
      row.appendChild(el('span', { class: 'otel-facet-name', text: value.value }));
      row.appendChild(el('span', { class: 'otel-facet-count', text: String(value.records) }));
      if (change !== undefined) {
        row.appendChild(el('span', {
          class: 'otel-facet-change is-' + (change > 0 ? 'up' : (change < 0 ? 'down' : 'flat')),
          text: (change > 0 ? '+' : '') + String(change)
        }));
      }
      host.appendChild(row);
    });
  }

  /**
   * **The full text** ⇒ ⇒ — the words of the rows ⇒ ⇒ — and the index
   * answers ⇒ ⇒ ⇒ — it is the index that knows the words ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function loadOtelFullText() {
    var words = (state.otelFullText || '').trim();
    if (!words) {
      state.otelHits = null;
      paintOtelHits();
      return Promise.resolve();
    }
    var path = '/api/otel/search?q=' + encodeURIComponent(words) + '&limit=50';
    return request(path).then(function (answer) {
      state.otelHits = (answer && answer.hits) || [];
      paintOtelHits();
    }).catch(function (error) {
      trace('✗ the full text: ' + errorMessage(error));
      state.otelHits = [];
      paintOtelHits();
    });
  }

  /**
   * **The hits** ⇒ ⇒ — the rows the words found ⇒ ⇒ — and the moment the
   * index that found them was built ⇒ ⇒ (the index is a snapshot ⇒ ⇒ ⇒).
   */
  function paintOtelHits() {
    var host = document.getElementById('sumimi-otel-hits');
    if (!host) return;
    clear(host);
    if (!state.otelHits) return;
    var hits = state.otelHits;
    if (!hits.length) {
      host.appendChild(el('div', { class: 'otel-facet-empty', text: t('otel.fullTextEmpty') }));
      return;
    }
    var built = hits[0].built_at;
    host.appendChild(el('div', { class: 'otel-hits-title' }, [
      el('span', { text: t('otel.fullTextTitle') }),
      built ? el('span', {
        class: 'otel-hits-built',
        text: t('otel.fullTextBuiltAt') + ' ' + new Date(built * 1000).toLocaleString()
      }) : null
    ]));
    hits.forEach(function (hit) {
      var row = el('div', { class: 'otel-hit-row' });
      if (hit.kind === 'otel_span') {
        row.appendChild(el('span', { class: 'otel-hit-kind', text: 'span' }));
      }
      if (hit.severity) {
        row.appendChild(el('span', { class: 'otel-hit-sev', text: String(hit.severity) }));
      }
      row.appendChild(el('span', { class: 'otel-hit-body', text: hit.body || '' }));
      if (hit.trace_id) {
        row.appendChild(el('span', { class: 'otel-hit-trace', text: hit.trace_id }));
      }
      host.appendChild(row);
    });
  }

  /**
   * **The panel** ⇒ ⇒ — the row's own detail ⇒ ⇒ — on the right ⇒ ⇒ ⇒ —
   * and the log and the span share it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function paintOtelPanel() {
    var holder = document.getElementById('sumimi-otel-panel');
    if (!holder) return;
    clear(holder);
    var detail = state.otelDetail;
    if (!detail) return;
    holder.classList.add('is-open');
    var head = el('div', { class: 'otel-panel-head' }, [
      el('span', { class: 'otel-panel-title', text: detail.kind === 'span' ? t('otel.span') : t('otel.record') }),
      el('button', {
        type: 'button',
        class: 'btn btn-ghost btn-sm otel-panel-close',
        text: t('otel.close'),
        onclick: function () {
          state.otelDetail = null;
          paintOtelLogs();
          paintOtelPanel();
        }
      })
    ]);
    holder.appendChild(head);
    holder.appendChild(detail.kind === 'span' ? otelSpanPanel() : otelLogPanel());
  }

  /**
   * **The record's own detail** ⇒ ⇒ — the facts, the attributes and the
   * ⇒ ⇒ raw text ⇒ ⇒ ⇒.
   */
  function otelLogPanel() {
    var detail = state.otelDetail;
    var logs = (state.otel && state.otel.logs) || [];
    var log = null;
    logs.forEach(function (row) { if (otelLogKey(row) === detail.key) log = row; });
    if (!log) return el('div', { class: 'otel-panel-empty', text: t('otel.noLogs') });
    var facts = [];
    facts.push({ name: t('otel.time'), value: otelStampHere(log.timestamp) });
    if (log.severity_text) facts.push({ name: t('otel.severity'), value: log.severity_text });
    if (log.event_name) facts.push({ name: t('otel.eventName'), value: log.event_name });
    if (log.trace_id) facts.push({ name: t('otel.trace'), value: log.trace_id });
    if (log.span_id) facts.push({ name: t('otel.span'), value: log.span_id });
    if (log.scope_name) facts.push({ name: t('otel.scope'), value: log.scope_name });
    if (log.resource_id) facts.push({ name: 'resource_id', value: log.resource_id });
    var attributes = otelAttributes(log.attributes);
    return el('div', { class: 'otel-panel-body' }, [
      el('div', { class: 'otel-detail-grid' }, facts.map(function (fact) {
        return el('div', { class: 'otel-detail-row' }, [
          el('span', { class: 'otel-detail-name', text: fact.name }),
          el('span', { class: 'otel-detail-value num', text: fact.value })
        ]);
      })),
      log.body ? el('p', { class: 'otel-panel-body-text', text: log.body }) : null,
      attributes ? el('p', { class: 'otel-detail-attributes' }, [
        el('b', { class: 'otel-detail-label', text: t('otel.attributes') }),
        el('span', { text: attributes })
      ]) : null,
      el('details', { class: 'otel-panel-raw' }, [
        el('summary', { text: t('otel.raw') }),
        el('pre', { class: 'num', text: JSON.stringify(log, null, 2) })
      ])
    ]);
  }

  /**
   * **The span's own detail** ⇒ ⇒ — three pages ⇒ ⇒ — the whole of it, the
   * ⇒ ⇒ fields, and the machine it ran on ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelSpanPanel() {
    var detail = state.otelDetail;
    var spans = (state.otel && state.otel.spans) || [];
    var span = null;
    spans.forEach(function (row) { if (row.span_id === detail.span_id) span = row; });
    if (!span) return el('div', { class: 'otel-panel-empty', text: t('otel.tracesEmpty') });
    var tabs = ['otel.overview', 'otel.parsed', 'otel.infrastructure'];
    var page = detail.page || 'otel.overview';
    var head = el('div', { class: 'otel-panel-tabs' }, tabs.map(function (name) {
      return el('button', {
        type: 'button',
        class: 'otel-panel-tab' + (page === name ? ' is-on' : ''),
        text: t(name),
        onclick: function () {
          state.otelDetail = { kind: 'span', span_id: span.span_id, page: name };
          paintOtelPanel();
        }
      });
    }));
    var body = null;
    if (page === 'otel.parsed') {
      var attributes = otelAttributes(span.attributes);
      body = el('div', { class: 'otel-panel-body' }, [
        attributes ? el('p', { class: 'otel-detail-attributes' }, [
          el('b', { class: 'otel-detail-label', text: t('otel.attributes') }),
          el('span', { text: attributes })
        ]) : el('p', { class: 'otel-panel-empty', text: t('otel.noAttributes') })
      ]);
    } else if (page === 'otel.infrastructure') {
      var meta = otelResourceNames()[span.resource_id] || {};
      body = el('div', { class: 'otel-panel-body' }, [
        el('div', { class: 'otel-detail-grid' }, [
          el('div', { class: 'otel-detail-row' }, [
            el('span', { class: 'otel-detail-name', text: 'resource_id' }),
            el('span', { class: 'otel-detail-value num', text: span.resource_id || '—' })
          ]),
          el('div', { class: 'otel-detail-row' }, [
            el('span', { class: 'otel-detail-name', text: t('otel.service') }),
            el('span', { class: 'otel-detail-value num', text: meta.name || '—' })
          ])
        ])
      ]);
    } else {
      var facts = [
        { name: t('otel.span'), value: span.span_id || '—' },
        { name: t('otel.parent'), value: span.parent_span_id || '—' },
        { name: t('otel.kind'), value: span.kind || '—' },
        { name: t('otel.time'), value: otelStampHere(span.start_timestamp) },
        { name: t('otel.duration'), value: otelSpanLength(span) },
        { name: t('otel.status'), value: span.status_message || String(span.status_code || '—') }
      ];
      body = el('div', { class: 'otel-panel-body' }, [
        el('div', { class: 'otel-detail-grid' }, facts.map(function (fact) {
          return el('div', { class: 'otel-detail-row' }, [
            el('span', { class: 'otel-detail-name', text: fact.name }),
            el('span', { class: 'otel-detail-value num', text: fact.value })
          ]);
        })),
        el('details', { class: 'otel-panel-raw' }, [
          el('summary', { text: t('otel.raw') }),
          el('pre', { class: 'num', text: JSON.stringify(span, null, 2) })
        ])
      ]);
    }
    return el('div', {}, [head, body]);
  }

  /**
   * **How long a span took** ⇒ ⇒ — its two moments ⇒ ⇒ — in milliseconds ⇒
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelSpanLength(span) {
    var start = otelMs(span.start_timestamp);
    var end = span.end_timestamp ? otelMs(span.end_timestamp) : start;
    if (!isFinite(start) || !isFinite(end) || end < start) return '—';
    return String(Math.round(end - start)) + ' ms';
  }

  /**
   * **The waterfall** ⇒ ⇒ — the chain as it happened ⇒ ⇒ — the spans by
   * ⇒ ⇒ their moments ⇒ ⇒ ⇒ — the children under their parent ⇒ ⇒ ⇒ — and
   * ⇒ ⇒ the records beside them ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function paintOtelWaterfall() {
    var holder = document.getElementById('sumimi-otel-waterfall');
    if (!holder) return;
    clear(holder);
    var spans = (state.otel && state.otel.spans) || [];
    if (!spans.length) return;
    var logs = (state.otel && state.otel.logs) || [];

    var first = null;
    var last = null;
    spans.forEach(function (span) {
      var start = otelMs(span.start_timestamp);
      var end = span.end_timestamp ? otelMs(span.end_timestamp) : start;
      if (!isFinite(start)) return;
      if (first === null || start < first) first = start;
      if (last === null || end > last) last = end;
    });
    if (first === null || last === null || last <= first) return;
    var span = Math.max(1, last - first);

    // **The colors of the services** ⇒ ⇒ — the same service is the same
    // ⇒ ⇒ color everywhere ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var palette = ['#4d9dff', '#7c5cff', '#22b8a0', '#e8912d', '#e05c5c', '#3fb950'];
    var colors = {};
    spans.forEach(function (row) {
      var name = otelServiceName(row.resource_id) || row.resource_id;
      if (!colors[name]) colors[name] = palette[Object.keys(colors).length % palette.length];
    });

    // **The children under their parent** ⇒ ⇒ — and the ones with no parent
    // ⇒ ⇒ are the roots ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var byParent = {};
    spans.forEach(function (row) {
      var key = row.parent_span_id || '';
      if (!byParent[key]) byParent[key] = [];
      byParent[key].push(row);
    });
    var logsBySpan = {};
    logs.forEach(function (row) {
      if (!row.span_id) return;
      if (!logsBySpan[row.span_id]) logsBySpan[row.span_id] = [];
      logsBySpan[row.span_id].push(row);
    });

    var rows = el('div', { class: 'otel-waterfall' });
    var draw = function (row, depth) {
      var start = otelMs(row.start_timestamp);
      var end = row.end_timestamp ? otelMs(row.end_timestamp) : start;
      var left = isFinite(start) ? ((start - first) / span) * 100 : 0;
      var width = isFinite(start) && isFinite(end) ? Math.max(0.6, ((end - start) / span) * 100) : 0.6;
      var color = colors[otelServiceName(row.resource_id) || row.resource_id] || '#4d9dff';
      var failed = Number(row.status_code) === 2;
      var bar = el('button', {
        type: 'button',
        class: 'otel-waterfall-bar' + (failed ? ' is-failed' : ''),
        style: 'left:' + left.toFixed(2) + '%;width:' + width.toFixed(2) + '%;background:' + color,
        title: row.name || '',
        onclick: function () {
          state.otelDetail = { kind: 'span', span_id: row.span_id, page: 'otel.overview' };
          paintOtelPanel();
        }
      });
      var line = el('div', { class: 'otel-waterfall-row' }, [
        el('span', {
          class: 'otel-waterfall-name',
          style: 'padding-left:' + (depth * 12) + 'px',
          text: row.name || row.span_id
        }),
        el('div', { class: 'otel-waterfall-track' }, [bar])
      ]);
      rows.appendChild(line);
      (byParent[row.span_id] || []).forEach(function (child) { draw(child, depth + 1); });
    };
    (byParent[''] || []).forEach(function (row) { draw(row, 0); });
    // **The spans whose parent is not there** ⇒ ⇒ — a chain that starts in
    // ⇒ ⇒ the middle ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var drawn = {};
    rows.querySelectorAll('.otel-waterfall-row').forEach(function (node) { drawn[node] = true; });
    spans.forEach(function (row) {
      if ((byParent[''] || []).indexOf(row) >= 0) return;
      if (row.parent_span_id && byParent[row.parent_span_id]) return;
      draw(row, 0);
    });

    holder.appendChild(rows);
  }

  /**
   * **The chains of the window** — the trace search.
   */
  function paintOtelTraces() {
    var host = document.getElementById('sumimi-otel-traces');
    if (!host) return;
    clear(host);
    var chains = state.otelTraces || [];
    if (!chains.length) {
      host.appendChild(el('div', { class: 'otel-facet-empty', text: t('otel.tracesEmpty') }));
      return;
    }
    chains.forEach(function (chain) {
      var row = el('button', {
        type: 'button',
        class: 'otel-trace-row' + (state.otelTrace === chain.trace_id ? ' is-on' : ''),
        onclick: function () { otelFollowTrace(chain.trace_id); }
      });
      row.appendChild(el('span', { class: 'otel-trace-name', text: chain.name || chain.trace_id }));
      row.appendChild(el('span', { class: 'otel-trace-service', text: chain.service || '' }));
      row.appendChild(el('span', {
        class: 'otel-trace-count',
        text: otelFormat('otel.traceSpans', { n: chain.spans })
      }));
      if (chain.errors) {
        row.appendChild(el('span', { class: 'otel-trace-errors', text: String(chain.errors) }));
      }
      host.appendChild(row);
    });
  }

  /**
   * **Filter by a value** ⇒ ⇒ — the filter's own language ⇒ ⇒ ⇒ — and the
   * value is quoted ⇒ ⇒ ⇒ (it may hold spaces) ⇒ ⇒ ⇒.
   */
  function otelFilterBy(value) {
    state.otelFilter = state.otelFacet.attribute + ' = "' + String(value).replace(/"/g, '\\"') + '"';
    writeHashState();
    loadOtelLogs(true);
    loadOtelFacet();
  }

  /**
   * **The four numbers that lead** — the services, the logs, the errors and
   * the rate the errors are of the logs.
   */
  /**
   * **The window the telemetry page draws** ⇒ ⇒ — the window the reader
   * asked for ⇒ ⇒ ⇒ — narrowed to the telemetry that is inside it ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **A wall shows what there is** ⇒ ⇒ — and a window of seven days
   * with three hours of telemetry in it is a wall with a sliver on it ⇒ ⇒ ⇒
   * ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ The page draws the telemetry's own extent**
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelWindow() {
    if (state.otel.window) return state.otel.window;
    var window = rangeWindow();
    var extent = otelExtent();
    if (!extent) return window;
    return { start: extent.start, end: extent.end };
  }

  /**
   * **The telemetry's own extent** ⇒ ⇒ — the first bucket that has rows in
   * it and the last one ⇒ ⇒ ⇒.
   */
  function otelExtent() {
    var overview = otelAllOverview();
    var resources = overview.byResource || [];
    var first = null;
    var last = null;
    resources.forEach(function (resource) {
      (resource.buckets || []).forEach(function (bucket) {
        var ms = otelMs(bucket.at);
        if (!isFinite(ms)) return;
        if (first === null || ms < first) first = ms;
        if (last === null || ms > last) last = ms;
      });
    });
    if (first === null || last === null) return null;
    return { start: first, end: last + otelBucketMs(rangeWindow()) };
  }

  function paintOtelTiles() {
    var holder = document.getElementById('sumimi-otel-tiles');
    if (!holder) return;
    clear(holder);
    // **The head is the instance's** ⇒ ⇒ — the view is what the column on
    // the left is about ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var overview = otelAllOverview();
    var totals = overview.totals || {};
    // **The minutes are the telemetry's own** ⇒ ⇒ — a wall with a sliver on
    // it would say "four logs a minute" for a day of traffic ⇒ ⇒ ⇒ ⇒.
    var window = otelWindow();
    var minutes = Math.max(1, (window.end - window.start) / 60000);
    var logs = Number(totals.logs) || 0;
    var errors = Number(totals.errors) || 0;

    var tiles = [
      // **The tile counts the services** ⇒ ⇒ — the pods are the resources
      // ⇒ ⇒ ⇒ — and a reader means services ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
      // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      {
        label: t('otel.tileResources'),
        value: num(otelServiceRows().length),
        kind: ''
      },
      { label: t('otel.tileLogsPerMinute'), value: (logs / minutes).toFixed(1), kind: '' },
      { label: t('otel.tileErrorsPerMinute'), value: (errors / minutes).toFixed(1), kind: errors ? 'is-neg' : '' },
      {
        label: t('otel.tileErrorRate'),
        value: (logs ? (errors / logs) * 100 : 0).toFixed(2) + '%',
        kind: errors ? 'is-neg' : ''
      }
    ];
    tiles.forEach(function (tile) {
      holder.appendChild(el('div', { class: 'otel-tile' + (tile.kind ? ' ' + tile.kind : '') }, [
        el('p', { class: 'otel-tile-value num', text: tile.value }),
        el('p', { class: 'otel-tile-label', text: tile.label })
      ]));
    });
  }

  /**
   * **The shape of the window** — the volume, and the decomposition.
   *
   * **One bar per bucket, one bar in total** ⇒ ⇒ (the buckets are not stacked
   * ⇒ ⇒ — the bar says how much, not of what ⇒ ⇒) ⇒ ⇒. **And the
   * decomposition is words** ⇒ ⇒ — not another chart ⇒ ⇒ ⇒.
   */
  function paintOtelShape() {
    var holder = document.getElementById('sumimi-otel-shape');
    if (!holder) return;
    clear(holder);
    var overview = otelOverview();
    var window = otelWindow();
    var axis = otelAxis(overview, window, otelBucketMs(window));

    var max = axis.buckets.reduce(function (top, bucket) { return Math.max(top, bucket.logs); }, 0);
    var bars = el('div', { class: 'otel-shape-bars' }, axis.buckets.map(function (bucket) {
      var height = max ? Math.max(2, Math.round((bucket.logs / max) * 100)) : 2;
      return el('button', {
        type: 'button',
        class: 'otel-shape-bar' + otelBucketKind(bucket),
        style: 'height:' + height + '%',
        title: otelMoment(bucket.at) + ' — ' + num(bucket.logs) + ' ' + t('otel.logCount') +
          (bucket.errors ? ' · ' + num(bucket.errors) + ' ' + t('otel.errorCount') : ''),
        // **A bucket is a window of its own** ⇒ ⇒ — clicking it says what
        // ⇒ ⇒ the reader wants to see ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        onclick: function () { otelSetWindow(bucket.at, bucket.at + otelBucketMs(window)); }
      });
    }));
    holder.appendChild(bars);

    // **The decomposition of the window is not drawn twice** ⇒ ⇒ — the
    // severity chips carry the same counts ⇒ ⇒ (one number, one place ⇒ ⇒
    // — the owner asked to lose the redundancy ⇒ ⇒ ⇒).
    if (!axis.buckets.length) {
      holder.appendChild(el('p', { class: 'otel-empty', text: t('otel.emptyWindow') }));
    }
  }

  /**
   * **The filters, drawn** — the chips with their counts.
   *
   * **The chips' counts are the window's** ⇒ ⇒ — they ignore the severity
   * filter itself ⇒ ⇒ (the same rule Datadog uses ⇒ ⇒ — choosing one
   * severity must not make the other severities' counts disappear ⇒ ⇒ ⇒).
   */
  function paintOtelFilters() {
    var chips = document.getElementById('sumimi-otel-chips');
    if (!chips) return;

    var counts = otelSeverityCounts(otelOverview());
    clear(chips);
    OTEL_BANDS.forEach(function (band) {
      var on = state.otelSeverities.indexOf(band.min) >= 0;
      chips.appendChild(el('button', {
        type: 'button',
        class: 'otel-sev-chip is-' + band.key + (on ? ' is-on' : ''),
        title: t('otel.sev.' + band.key),
        'aria-pressed': on ? 'true' : 'false',
        onclick: function () { otelToggleSeverity(band.min); }
      }, [
        el('span', { class: 'otel-sev-chip-name', text: t('otel.sev.' + band.key) }),
        el('span', { class: 'otel-sev-chip-count num', text: num(counts[band.key] || 0) })
      ]));
    });
  }


  /**
   * **The services** — one entry each, in the column on the left.
   */
  function paintOtelServices() {
    var holder = document.getElementById('sumimi-otel-services');
    if (!holder) return;
    clear(holder);
    var rows = otelViewRows();

    var counter = document.getElementById('sumimi-otel-service-count');
    if (counter) {
      // **The count is of the services** ⇒ ⇒ — the summary above them is
      // not a service ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      counter.textContent = otelFormat('otel.serviceCount', { n: num(Math.max(0, rows.length - 1)) });
      counter.setAttribute('title', t('otel.services'));
    }

    if (!rows.length) {
      holder.appendChild(el('div', { class: 'empty' }, [
        el('p', { class: 'empty-title', text: t('otel.noServices') }),
        el('p', { class: 'empty-hint', text: t('otel.noTelemetryHint') })
      ]));
      return;
    }
    var window = otelWindow();
    var axis = otelAxis(otelAllOverview(), window, otelBucketMs(window));
    rows.forEach(function (row) {
      holder.appendChild(otelViewEntry(row, axis));
    });
  }

  /**
   * **One service** — its name, the number that leads, the errors and the
   * strip.
   *
   * **It is an entry in a narrow column** ⇒ ⇒ — not a card ⇒ ⇒ ⇒ (a card
   * wants a wide box ⇒ ⇒ — the column is 260px ⇒ ⇒ — and a card's big
   * number would eat the list ⇒ ⇒ ⇒). **The chosen one says so with the
   * accent** ⇒ ⇒ — the accent says it before the reader reads a word ⇒ ⇒ ⇒.
   */
  function otelViewEntry(row, axis) {
    var viewId = row.id === '*' ? '*' : 'svc:' + row.id;
    var selected = state.otelView === viewId;
    var aligned = otelAlign(row.buckets, axis.step);
    var cells = axis.buckets.map(function (bucket) {
      return aligned[bucket.at] || { at: bucket.at, logs: 0, errors: 0 };
    });

    var facts = [];
    if (row.kind) facts.push(row.kind);
    if (row.namespace) facts.push(row.namespace);
    if (row.version) facts.push(row.version);
    // **The pods it has** ⇒ ⇒ — a service is a set of them ⇒ ⇒ ⇒.
    if (row.ids && row.ids.length > 1) {
      facts.push(otelFormat('otel.servicePods', { n: num(row.ids.length) }));
    }
    if (row.host) facts.push(row.host);

    return el('div', {
      class: 'otel-svc' + (row.id === '*' ? ' is-all' : '') + (selected ? ' is-on' : ''),
      role: 'button',
      tabindex: '0',
      'aria-pressed': selected ? 'true' : 'false',
      title: (selected ? t('otel.serviceSelected') + ' · ' : '') + facts.join(' · '),
      onclick: function () { otelSelectView(viewId); },
      onkeydown: function (event) {
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          otelSelectView(viewId);
        }
      }
    }, [
      el('span', { class: 'otel-svc-head' }, [
        el('span', { class: 'otel-svc-name', text: row.name }),
        row.kind ? el('span', { class: 'otel-svc-kind', text: row.kind }) : null
      ]),
      el('span', { class: 'otel-svc-numbers' }, [
        el('span', { class: 'otel-svc-logs num', text: num(row.logs) }),
        el('span', { class: 'otel-svc-errors num', text: num(row.errors) + ' ' + t('otel.errorCount') })
      ]),
      otelStrip(cells)
    ]);
  }

  /**
   * **The strip** — one cell per bucket.
   *
   * **The height carries the volume** ⇒ ⇒ and **the colour carries the
   * worst of what happened in it** ⇒ ⇒ ⇒. **It is one focusable thing** ⇒ ⇒
   * — the arrows move the cursor along it ⇒ ⇒ — because ninety focus stops
   * would make the page unusable ⇒ ⇒ ⇒.
   */
  /**
   * **The colour of a bucket** ⇒ ⇒ — by how much of it is wrong ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **The rate, not the presence** ⇒ ⇒ — a bucket that has one error in
   * two hundred is not the same as a bucket that has one in four ⇒ ⇒ ⇒ — and
   * "has an error" paints a whole wall red on a busy instance ⇒ ⇒ ⇒ ⇒.
   */
  function otelBucketKind(bucket) {
    var logs = Number(bucket.logs) || 0;
    if (!logs) return ' is-empty';
    var errors = Number(bucket.errors) || 0;
    if (!errors) return '';
    var rate = errors / logs;
    if (rate >= 0.25) return ' is-error';
    if (rate >= 0.05) return ' is-warn';
    return '';
  }

  function otelStrip(cells) {
    var totalLogs = cells.reduce(function (sum, cell) { return sum + cell.logs; }, 0);
    var totalErrors = cells.reduce(function (sum, cell) { return sum + cell.errors; }, 0);
    var max = cells.reduce(function (top, cell) { return Math.max(top, cell.logs); }, 0);
    var nodes = cells.map(function (cell, index) {
      var height = max ? Math.max(6, Math.round((cell.logs / max) * 100)) : 2;
      var node = el('span', {
        class: 'otel-strip-cell' + otelBucketKind(cell),
        style: 'height:' + height + '%',
        title: otelMoment(cell.at) + ' — ' + num(cell.logs) + ' ' + t('otel.logCount') +
          (cell.errors ? ' · ' + num(cell.errors) + ' ' + t('otel.errorCount') : '')
      });
      node.setAttribute('data-otel-cell', String(index));
      return node;
    });

    var bar = el('div', {
      class: 'otel-strip' + (cells.length > 90 ? ' is-small' : ''),
      tabindex: '0',
      role: 'img',
      'aria-label': otelFormat('otel.stripLabel', { n: num(totalLogs), m: num(totalErrors) }),
      onkeydown: function (event) { otelStripCursor(event, bar, nodes); }
    }, nodes);

    return bar;
  }

  /** **The cursor along the strip** — the arrows, Home, End and Escape. */
  function otelStripCursor(event, bar, cells) {
    var at = cells.indexOf(bar.querySelector('.is-cursor'));
    if (event.key === 'ArrowRight') at = at < 0 ? 0 : Math.min(at + 1, cells.length - 1);
    else if (event.key === 'ArrowLeft') at = at < 0 ? cells.length - 1 : Math.max(at - 1, 0);
    else if (event.key === 'Home') at = 0;
    else if (event.key === 'End') at = cells.length - 1;
    else if (event.key === 'Escape') at = -1;
    else return;
    event.preventDefault();
    cells.forEach(function (cell) { cell.classList.remove('is-cursor'); });
    if (at < 0) return;
    var cell = cells[at];
    if (!cell) return;
    cell.classList.add('is-cursor');
    cell.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  }

  /**
   * **The logs** — the newest of them, and the truth about the truncation.
   */
  function paintOtelLogs() {
    var holder = document.getElementById('sumimi-otel-logs');
    var foot = document.getElementById('sumimi-otel-logs-foot');
    if (!holder) return;
    // **Where the reader is** ⇒ ⇒ — the list is drawn again from time to
    // time ⇒ ⇒ (and a row that opens pushes the rest down ⇒ ⇒) ⇒ ⇒ ⇒.
    var old = holder.querySelector('.otel-log-list');
    if (old) otelLogScroll = old.scrollTop;
    if (otelLogScrollReset) {
      otelLogScroll = 0;
      otelLogScrollReset = false;
    }
    clear(holder);
    if (foot) clear(foot);
    var logs = (state.otel && state.otel.logs) || [];
    if (!logs.length) {
      holder.appendChild(el('div', { class: 'empty' }, [
        el('p', { class: 'empty-title', text: t('otel.noLogs') }),
        el('p', { class: 'empty-hint', text: t('otel.noLogsHint') })
      ]));
      return;
    }

    // **The truth about the truncation** ⇒ ⇒ — the list shows the newest of
    // them, and it says how many there are ⇒ ⇒ ⇒ (it sits in the foot ⇒ ⇒ —
    // it does not scroll away with the list ⇒ ⇒ ⇒).
    var total = otelLogTotal();
    if (total > logs.length && foot) {
      var narrowed = state.otelSeverities.length || state.otelSearch ||
        (state.otelView && state.otelView !== '*');
      if (hidden) {
        foot.appendChild(el('p', {
          class: 'otel-hint',
          text: otelFormat('otel.hiddenRows', { n: num(hidden) })
        }));
      }
      foot.appendChild(el('p', {
        class: 'otel-hint',
        text: otelFormat(narrowed ? 'otel.showingFiltered' : 'otel.showing', {
          shown: num(logs.length),
          total: num(total)
        })
      }));
    }

    var list = el('div', { class: 'otel-log-list' });
    // **The rows that say the same thing again** ⇒ ⇒ — hidden when the noise
    // ⇒ ⇒ is off ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var shown = logs;
    var hidden = 0;
    if (state.otelDenoise) {
      var last = null;
      shown = [];
      logs.forEach(function (log) {
        var body = log.body || '';
        if (body && body === last) { hidden += 1; return; }
        last = body;
        shown.push(log);
      });
    }
    shown.forEach(function (log) { list.appendChild(otelLogRow(log)); });
    holder.appendChild(list);
    // **The reader stays where they are** ⇒ ⇒ — the list is drawn again ⇒ ⇒
    // (a row that opens, a poll, the next page) ⇒ ⇒ — and the place is kept
    // ⇒ ⇒ ⇒.
    list.scrollTop = otelLogScroll;

    // **The cursor, not the page numbers** ⇒ ⇒ — the next page is the older
    // rows, and the server knows where they start ⇒ ⇒ (it is in the foot ⇒ ⇒
    // — the reader does not have to scroll past two hundred rows to find it
    // ⇒ ⇒ ⇒).
    if (state.otel.next && foot) {
      foot.appendChild(el('button', {
        type: 'button',
        class: 'btn btn-sm otel-more',
        text: t('otel.loadMore'),
        onclick: function () { loadOtelLogs(false); }
      }));
    }
  }

  /**
   * **One log record** — the moment, the severity, the body and the bones.
   */
  function otelLogRow(log) {
    var band = otelBand(log.severity_number);
    var key = otelLogKey(log);
    // **The row is open when the panel is on it** ⇒ ⇒ — the panel is the
    // ⇒ ⇒ detail ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var open = !!(state.otelDetail && state.otelDetail.kind === 'log' && state.otelDetail.key === key);

    var bones = [];
    if (log.state) bones.push(el('span', { class: 'otel-bone', text: log.state }));
    if (log.state_from) bones.push(el('span', { class: 'otel-bone is-from', text: log.state_from }));
    if (log.state_to) bones.push(el('span', { class: 'otel-bone is-to', text: log.state_to }));
    if (log.comment) bones.push(el('span', { class: 'otel-comment', text: log.comment }));

    var service = otelServiceName(log.resource_id);

    var row = el('div', {
      class: 'otel-log' + (open ? ' is-open' : ''),
      'data-key': key,
      role: 'button',
      tabindex: '0',
      'aria-expanded': open ? 'true' : 'false',
      onclick: function (event) {
        // **A reader who is copying is left alone** ⇒ ⇒ — the click at the
        // end of a drag would close the row under their hands ⇒ ⇒ ⇒ ⇒ ⇒
        // **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        if (otelTextIsSelected(event)) return;
        otelToggleLog(key);
      },
      onkeydown: function (event) {
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          otelToggleLog(key);
        }
      }
    }, [
      state.otelColumns.time ? el('span', { class: 'otel-log-time num', text: otelStampHere(log.timestamp) }) : null,
      state.otelColumns.severity ? el('span', { class: 'otel-sev-chip is-' + band + ' is-static' }, [
        el('span', { class: 'otel-sev-chip-name', text: log.severity_text || t('otel.sev.' + band) })
      ]) : null,
      (state.otelColumns.service && service) ? el('span', { class: 'otel-log-service', text: service }) : null,
      state.otelColumns.body ? el('span', { class: 'otel-log-body', text: log.body || '' }) : null,
      bones.length ? el('span', { class: 'otel-bones' }, bones) : null,
      // **The chevron opens it** ⇒ ⇒ — the row itself is text to select
      // ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      el('button', {
        type: 'button',
        class: 'otel-log-expand',
        title: open ? t('otel.collapse') : t('otel.expand'),
        'aria-label': open ? t('otel.collapse') : t('otel.expand'),
        text: open ? '▾' : '▸',
        onclick: function (event) {
          event.stopPropagation();
          otelToggleLog(key);
        }
      })
    ]);
    if (open) row.appendChild(otelLogDetails(log));
    return row;
  }

  /**
   * **Was the reader selecting text?** ⇒ ⇒ — and not the tail of an old
   * selection somewhere else on the page ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelTextIsSelected(event) {
    var selection = window.getSelection && window.getSelection();
    // **A collapsed selection is no selection** ⇒ ⇒ — and a selection that
    // is not collapsed is the reader's ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if (!selection || selection.isCollapsed) return false;
    var anchor = selection.anchorNode;
    var row = event && event.target && event.target.closest ? event.target.closest('.otel-log') : null;
    if (!row || !anchor) return false;
    // **And it is in this row** ⇒ ⇒ — a selection somewhere else on the page
    // must not stop the row from opening ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    return row.contains(anchor);
  }

  /** **The details of one record** — the attributes, the trace and the span. */
  function otelLogDetails(log) {
    var facts = [];
    // **The trace is a way in** ⇒ ⇒ — it is the chain of one request ⇒ ⇒
    // ⇒ — and clicking it shows the whole chain ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒
    // ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if (log.trace_id) {
      facts.push({
        name: t('otel.trace'),
        button: el('button', {
          type: 'button',
          class: 'otel-trace-link num',
          text: log.trace_id,
          title: t('otel.followTrace'),
          onclick: function (event) {
            event.stopPropagation();
            otelFollowTrace(log.trace_id);
          }
        })
      });
    } else {
      facts.push({ name: t('otel.trace'), value: '—' });
    }
    facts.push({ name: t('otel.span'), value: log.span_id || '—' });
    facts.push({ name: t('otel.observed'), value: otelStampHere(log.observed_timestamp) || '—' });
    if (log.severity_number !== null && log.severity_number !== undefined) {
      facts.push({ name: 'severity_number', value: String(log.severity_number) });
    }
    if (log.flags !== null && log.flags !== undefined) facts.push({ name: 'flags', value: String(log.flags) });
    if (log.scope_name) facts.push({ name: 'scope', value: log.scope_name });
    if (log.resource_id) facts.push({ name: 'resource_id', value: log.resource_id });

    var attributes = otelAttributes(log.attributes);
    var detail = el('div', { class: 'otel-log-detail' }, [
      el('div', { class: 'otel-detail-grid' }, facts.map(function (fact) {
        return el('div', { class: 'otel-detail-row' }, [
          el('span', { class: 'otel-detail-name', text: fact.name }),
          fact.button || el('span', { class: 'otel-detail-value num', text: fact.value })
        ]);
      })),
      attributes ? el('p', { class: 'otel-detail-attributes' }, [
        el('b', { class: 'otel-detail-label', text: t('otel.attributes') }),
        el('span', { text: attributes })
      ]) : null
    ]);
    // **The details do not close themselves** ⇒ ⇒ — the reader is in here
    // ⇒ ⇒ ⇒ — copying a value, following a trace ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒
    // ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    detail.addEventListener('click', function (event) { event.stopPropagation(); });
    return detail;
  }

  /**
   * **The name of the service a record is from** ⇒ ⇒ — the pod's resource
   * ⇒ ⇒ ⇒ — and the service is the name the pods share ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒
   * ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelServiceName(resourceId) {
    if (!resourceId) return '';
    var meta = otelResourceNames()[resourceId];
    return (meta && meta.name) || '';
  }

  /** **Open one record, or close it.** */
  function otelToggleLog(key) {
    // **The panel is the detail** ⇒ ⇒ — one way to see a row whole ⇒ ⇒ —
    // ⇒ ⇒ ⇒ (not a second way) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var detail = state.otelDetail;
    if (detail && detail.kind === 'log' && detail.key === key) {
      state.otelDetail = null;
    } else {
      state.otelDetail = { kind: 'log', key: key };
    }
    paintOtelLogs();
    paintOtelPanel();
  }

  /** **The key of one record** — the moment, the resource and the body. */
  function otelLogKey(log) {
    return String(log.timestamp) + '|' + String(log.resource_id) + '|' + String(log.body || '');
  }

  /**
   * **The metrics** — the names as chips, and the chosen one's series.
   */
  function paintOtelMetrics() {
    var holder = document.getElementById('sumimi-otel-metrics');
    if (!holder) return;
    clear(holder);
    var names = (state.otel && state.otel.metricNames) || [];
    if (!names.length) {
      holder.appendChild(el('div', { class: 'empty' }, [
        el('p', { class: 'empty-title', text: t('otel.noMetrics') }),
        el('p', { class: 'empty-hint', text: t('otel.noMetricsHint') })
      ]));
      return;
    }

    // **The group by** ⇒ ⇒ — the attribute the series are cut by ⇒ ⇒ — and
    // ⇒ ⇒ none ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var group = el('select', {
      class: 'field-input otel-group-by',
      id: 'sumimi-otel-group-by',
      'aria-label': t('otel.groupBy')
    });
    group.appendChild(el('option', { value: '', text: t('otel.groupByNone') }));
    (state.otelFacet.attributes || []).forEach(function (name) {
      group.appendChild(el('option', { value: name, text: name }));
    });
    group.value = state.otelGroupBy;
    group.addEventListener('change', function () {
      state.otelGroupBy = group.value;
      writeHashState();
      loadOtelSeries();
    });
    holder.appendChild(el('div', { class: 'otel-metric-explorer' }, [
      el('span', { class: 'otel-filter-label', text: t('otel.groupBy') }),
      group
    ]));

    holder.appendChild(el('div', { class: 'otel-metric-chips' }, names.map(function (row) {
      var on = state.otelMetric === row.name;
      return el('button', {
        type: 'button',
        class: 'otel-metric-chip' + (on ? ' is-on' : ''),
        title: row.name + ' · ' + row.kind + (row.unit ? ' · ' + row.unit : '') + ' · ' +
          otelFormat('otel.metricPoints', { n: num(row.points) }),
        'aria-pressed': on ? 'true' : 'false',
        onclick: function () {
          state.otelMetric = row.name;
          writeHashState();
          loadOtelSeries();
        }
      }, [
        el('span', { class: 'otel-metric-chip-name', text: row.name }),
        el('span', { class: 'otel-metric-chip-count num', text: num(row.points) })
      ]);
    })));

    var answer = state.otel.series;
    if (!answer || !answer.series || !answer.series.length) {
      holder.appendChild(el('p', { class: 'empty-hint', text: t('otel.metricEmpty') }));
      return;
    }

    var chosen = otelChosenSeries(answer);
    var points = otelChartPoints(answer, chosen);
    holder.appendChild(el('p', {
      class: 'otel-metric-caption',
      text: answer.name + (answer.unit ? ' · ' + answer.unit : '') + (answer.kind ? ' · ' + answer.kind : '') +
        (chosen ? ' · ' + otelSeriesLabel(chosen) : '')
    }));
    var chart = el('div', { class: 'otel-chart', id: 'sumimi-otel-chart' });
    holder.appendChild(chart);
    if (!points.length) {
      chart.appendChild(el('p', { class: 'empty-hint', text: t('otel.metricEmpty') }));
      return;
    }
    drawChart(chart, points, null, 'auto');
  }

  /** **The series that is drawn** — the chosen service's, or the first. */
  function otelChosenSeries(answer) {
    var list = answer.series || [];
    var chosen = null;
    // **The view is a set of pods** ⇒ ⇒ — and the series carry the pod
    // ⇒ ⇒ ⇒ — so any of the view's pods is the view's series ⇒ ⇒ ⇒ ⇒ ⇒
    // **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var ids = otelViewIds(otelCurrentView());
    if (ids.length) {
      list.forEach(function (row) {
        if (!chosen && ids.indexOf(row.resource_id) >= 0) chosen = row;
      });
    }
    return chosen || list[0] || null;
  }

  /**
   * **What one series is about** — the attribute it is grouped by, or the
   * service it belongs to.
   */
  function otelSeriesLabel(chosen) {
    if (chosen.key) return chosen.key;
    var names = otelResourceNames();
    var meta = names[chosen.resource_id];
    return (meta && meta.name) || chosen.resource_id || '';
  }

  /**
   * **The exemplars of a bucket** ⇒ ⇒ — the traces the points stand for ⇒ ⇒
   * ⇒ ⇒ — and they are kept as JSON text ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelExemplars(text) {
    if (!text) return [];
    try {
      var list = JSON.parse(text);
      if (!Array.isArray(list)) return [];
      return list.filter(function (row) { return row && row.trace_id; });
    } catch (error) {
      return [];
    }
  }

  /** **The chart's points** — the buckets of one series. */
  function otelChartPoints(answer, chosen) {
    if (!chosen) return [];
    var noun = answer.unit || 'points';
    return (chosen.buckets || []).map(function (bucket) {
      var value = bucket.sum !== null && bucket.sum !== undefined
        ? bucket.sum
        : (bucket.count !== null && bucket.count !== undefined ? bucket.count : 0);
      var iso = new Date(otelMs(bucket.at)).toISOString();
      return {
        name: chosen.key || chosen.resource_id || answer.name,
        value: Number(value) || 0,
        date: iso,
        label: momentLabel(iso),
        noun: noun,
        // **The exemplars** ⇒ ⇒ — the traces the points stand for ⇒ ⇒ ⇒ —
        // ⇒ ⇒ and the chart marks where they are ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        exemplars: otelExemplars(bucket.exemplars)
      };
    });
  }

  // --- the telemetry: the views -------------------------------------------------

  /**
   * **The views** — the column on the left.
   *
   * ⇒ ⇒ **The first one is the whole instance** ⇒ ⇒ — and the rest are the
   * services ⇒ ⇒ ⇒ — and later the reader's own groups of services will sit
   * here too ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelViews() {
    var views = [{ id: '*', label: t('otel.viewAll'), all: true, services: null }];
    otelServiceRows().forEach(function (row) {
      views.push({ id: 'svc:' + row.id, label: row.id, services: [row.id] });
    });
    return views;
  }

  /** **The view that is on screen** — the whole instance unless the reader chose one. */
  function otelCurrentView() {
    var views = otelViews();
    var id = state.otelView || '*';
    for (var i = 0; i < views.length; i++) if (views[i].id === id) return views[i];
    return views[0];
  }

  /**
   * **The pods of a view** ⇒ ⇒ — the ids the server's filters need ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **The whole instance has no ids** ⇒ ⇒ — nothing is filtered ⇒ ⇒
   * ⇒ — and a view is a set of pods ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelViewIds(view) {
    if (!view || !view.services) return [];
    var ids = [];
    otelServiceRows().forEach(function (row) {
      if (view.services.indexOf(row.id) >= 0) ids = ids.concat(row.ids);
    });
    return ids;
  }

  /**
   * **Each view keeps its own filters** ⇒ ⇒ — the search, the severities and
   * the metric belong to the view the reader was looking at ⇒ ⇒ ⇒ ⇒ ⇒
   * **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelSaveViewState() {
    state.otelViewStates[state.otelView || '*'] = {
      search: state.otelSearch,
      severities: (state.otelSeverities || []).slice(),
      metric: state.otelMetric
    };
  }

  function otelLoadViewState() {
    var saved = state.otelViewStates[state.otelView || '*'] || {};
    state.otelSearch = saved.search || '';
    state.otelSeverities = (saved.severities || []).slice();
    state.otelMetric = saved.metric || '';
  }

  /**
   * **The trace that is on screen** ⇒ ⇒ — its id, how many records, the
   * services it crossed, how long it took and how it ended ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **The chain is the answer** ⇒ ⇒ — a reader who follows a trace
   * wants to know where the request went and what it cost ⇒ ⇒ ⇒ ⇒ ⇒
   * **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelTraceHeader() {
    var holder = document.getElementById('sumimi-otel-trace');
    if (!holder) return;
    clear(holder);
    if (!state.otelTrace) return;

    var logs = (state.otel && state.otel.logs) || [];
    var spans = (state.otel && state.otel.spans) || [];
    var services = [];
    var first = null;
    var last = null;
    var worst = 0;
    logs.forEach(function (log) {
      var name = otelServiceName(log.resource_id);
      if (name && services.indexOf(name) < 0) services.push(name);
      var at = otelMs(log.timestamp);
      if (isFinite(at)) {
        if (first === null || at < first) first = at;
        if (last === null || at > last) last = at;
      }
      var severity = Number(log.severity_number) || 0;
      if (severity > worst) worst = severity;
    });

    // **The spans are the truth about the chain** ⇒ ⇒ — they have the two
    // moments ⇒ ⇒ (a log record has one) ⇒ ⇒ ⇒ — so the header's numbers
    // come from them when they are there ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var spanServices = [];
    var spanFirst = null;
    var spanLast = null;
    var spanFailed = false;
    spans.forEach(function (span) {
      var name = otelServiceName(span.resource_id);
      if (name && spanServices.indexOf(name) < 0) spanServices.push(name);
      var start = otelMs(span.start_timestamp);
      var end = span.end_timestamp ? otelMs(span.end_timestamp) : start;
      if (isFinite(start)) {
        if (spanFirst === null || start < spanFirst) spanFirst = start;
        if (spanLast === null || end > spanLast) spanLast = end;
      }
      if (Number(span.status_code) === 2) spanFailed = true;
    });
    if (spans.length) {
      services = spanServices;
      first = spanFirst;
      last = spanLast;
    }

    var parts = [
      el('span', { class: 'otel-trace-id num', text: state.otelTrace }),
      el('span', { class: 'otel-trace-fact', text: otelFormat('otel.traceRecords', { n: num(logs.length) }) })
    ];
    if (spans.length) {
      parts.push(el('span', {
        class: 'otel-trace-fact num',
        text: otelFormat('otel.traceSpans', { n: num(spans.length) })
      }));
    }
    if (services.length) {
      parts.push(el('span', {
        class: 'otel-trace-fact',
        text: otelFormat('otel.traceServices', { n: num(services.length) }) + ' · ' + services.join(' → ')
      }));
    }
    if (first !== null && last !== null && last > first) {
      parts.push(el('span', { class: 'otel-trace-fact num', text: latency(last - first) }));
    }
    if (spanFailed) {
      parts.push(el('span', {
        class: 'otel-trace-fact is-error',
        text: t('otel.sev.ERROR')
      }));
    } else if (worst) {
      parts.push(el('span', {
        class: 'otel-trace-fact is-' + otelBand(worst),
        text: otelFormat('otel.traceOutcome', { sev: t('otel.sev.' + otelBand(worst)) })
      }));
    }
    parts.push(el('button', {
      type: 'button',
      class: 'btn btn-ghost btn-sm otel-trace-leave',
      text: t('otel.leaveTrace'),
      onclick: function () { otelFollowTrace(state.otelTrace); }
    }));

    holder.appendChild(el('div', { class: 'otel-trace-head' }, parts));
    // **The waterfall** ⇒ ⇒ — the chain of the spans themselves ⇒ ⇒ ⇒ — and
    // it is under the header ⇒ ⇒ (the header says which trace this is, the
    // waterfall says what it did) ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var falls = otelWaterfall(spans);
    if (falls) holder.appendChild(falls);
  }

  /**
   * **The waterfall** ⇒ ⇒ — the spans of one trace, drawn as the bars they
   * are ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **A span has two moments** ⇒ ⇒ — when it began and when it ended ⇒ ⇒
   * ⇒ — and the bar is the difference ⇒ ⇒ ⇒ — so the picture is the real
   * time of the work, not the records that happened to be logged ⇒ ⇒ ⇒ ⇒ ⇒
   * **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **The nesting is the parent** ⇒ ⇒ — a span whose parent is on the
   * screen is one step deeper ⇒ ⇒ ⇒ — and the depth is the indentation ⇒ ⇒
   * ⇒.
   */
  function otelWaterfall(spans) {
    if (!spans || !spans.length) return null;

    var byId = {};
    spans.forEach(function (span) { byId[span.span_id] = span; });
    var depthOf = function (span) {
      var depth = 0;
      var parent = span.parent_span_id ? byId[span.parent_span_id] : null;
      var guard = 0;
      while (parent && guard < 32) {
        depth++;
        parent = parent.parent_span_id ? byId[parent.parent_span_id] : null;
        guard++;
      }
      return depth;
    };

    // **The extent of the chain** ⇒ ⇒ — the first span's beginning and the
    // last span's end ⇒ ⇒ ⇒.
    var first = null;
    var last = null;
    spans.forEach(function (span) {
      var start = otelMs(span.start_timestamp);
      var end = span.end_timestamp ? otelMs(span.end_timestamp) : start;
      if (!isFinite(start)) return;
      if (first === null || start < first) first = start;
      if (last === null || end > last) last = end;
    });
    if (first === null) return null;
    var total = Math.max(last - first, 0.001);

    var rows = spans.map(function (span) {
      var start = otelMs(span.start_timestamp);
      var end = span.end_timestamp ? otelMs(span.end_timestamp) : start;
      var left = ((start - first) / total) * 100;
      var width = ((end - start) / total) * 100;
      // **A bar that is thinner than a hair is still a bar** ⇒ ⇒ — the
      // reader has to see that the work happened ⇒ ⇒ ⇒.
      if (width < 0.4) width = 0.4;
      if (left > 99.6) left = 99.6;
      var kind = span.kind || 'unspecified';
      var failed = Number(span.status_code) === 2;
      var service = otelServiceName(span.resource_id) || '—';
      var depth = depthOf(span);
      var duration = (end - start);
      return el('div', { class: 'otel-fall' }, [
        el('div', { class: 'otel-fall-name', style: 'padding-left:' + (depth * 12) + 'px' }, [
          el('span', { class: 'otel-fall-service', text: service }),
          el('span', { class: 'otel-fall-op', text: span.name || '—' })
        ]),
        el('div', { class: 'otel-fall-track' }, [
          el('div', {
            class: 'otel-fall-bar is-' + kind + (failed ? ' is-error' : ''),
            style: 'left:' + left.toFixed(3) + '%;width:' + width.toFixed(3) + '%'
          })
        ]),
        el('div', { class: 'otel-fall-dur num', text: latency(duration) })
      ]);
    });

    return el('div', { class: 'otel-falls' }, [
      el('div', { class: 'otel-fall-head' }, [
        el('span', { class: 'otel-fall-col-name', text: t('otel.fallService') }),
        el('span', { class: 'otel-fall-col-time', text: t('otel.fallTime') }),
        el('span', { class: 'otel-fall-col-dur', text: t('otel.fallDuration') })
      ])
    ].concat(rows));
  }

  // --- the telemetry: the small helpers --------------------------------------

  /**
   * **The whole instance's shape** ⇒ ⇒ — what the column on the left is made
   * of ⇒ ⇒ ⇒.
   */
  function otelAllOverview() {
    return (state.otel && state.otel.overview) || {};
  }

  /**
   * **The view's own shape** ⇒ ⇒ — what the right side draws ⇒ ⇒ ⇒.
   */
  function otelOverview() {
    return (state.otel && state.otel.viewOverview) || otelAllOverview();
  }

  /**
   * **The bucket of this page** — about sixty to eighty of them, whatever the
   * window is.
   *
   * **The web side has no minute** ⇒ ⇒ — its ladder is hour, day, week, month
   * ⇒ ⇒ — but telemetry wants minutes ⇒ ⇒ (an hour of logs is a thousand
   * rows, and the reader wants to see the burst inside it ⇒ ⇒) ⇒ ⇒.
   */
  function otelBucketMs(window) {
    var ms = (window.end - window.start) || 1;
    if (ms <= 3600000) return 60000;
    if (ms <= 6 * 3600000) return 300000;
    if (ms <= 2 * 86400000) return 900000;
    if (ms <= 14 * 86400000) return 3600000;
    if (ms <= 90 * 86400000) return 86400000;
    return 604800000;
  }

  /** **The bucket a moment falls into** — the start of it, in milliseconds. */
  function otelBucketStart(nanos, bucketMs) {
    var ms = otelMs(nanos);
    if (!isFinite(ms)) return 0;
    return Math.floor(ms / bucketMs) * bucketMs;
  }

  /**
   * **The buckets of the window** — every one of them, in order.
   *
   * **The server sends the buckets that have rows in them** ⇒ ⇒ — so the
   * empty ones are put back here ⇒ ⇒ (a hole in the shape would read as a
   * hole in the data ⇒ ⇒) ⇒ ⇒.
   */
  function otelAxis(overview, window, bucketMs) {
    var resources = overview.byResource || [];
    var first = null;
    var last = null;
    resources.forEach(function (resource) {
      (resource.buckets || []).forEach(function (bucket) {
        var ms = otelMs(bucket.at);
        if (!isFinite(ms)) return;
        if (first === null || ms < first) first = ms;
        if (last === null || ms > last) last = ms;
      });
    });

    // **The window's own buckets** ⇒ ⇒ — unless the window is everything ⇒ ⇒
    // (then the data's own extent is the window ⇒ ⇒) ⇒ ⇒.
    var from;
    var to;
    if (window.everything) {
      if (first === null) return { step: bucketMs, buckets: [] };
      from = first;
      to = last;
    } else {
      from = Math.floor(window.start / bucketMs) * bucketMs;
      to = Math.floor((window.end - 1) / bucketMs) * bucketMs;
      if (to < from) to = from;
    }

    // **No more than four hundred bars** ⇒ ⇒ — a wall wider than the screen
    // is not a wall ⇒ ⇒.
    var step = bucketMs;
    while ((to - from) / step > 400) step *= 4;

    var totals = {};
    resources.forEach(function (resource) {
      (resource.buckets || []).forEach(function (bucket) {
        var at = otelBucketStart(bucket.at, step);
        var slot = totals[at] || (totals[at] = { at: at, logs: 0, errors: 0 });
        slot.logs += Number(bucket.logs) || 0;
        slot.errors += Number(bucket.errors) || 0;
      });
    });

    var buckets = [];
    var start = Math.floor(from / step) * step;
    for (var at = start; at <= to; at += step) {
      buckets.push(totals[at] || { at: at, logs: 0, errors: 0 });
    }
    return { step: step, buckets: buckets };
  }

  /** **One resource's buckets, on the axis's own steps.** */
  function otelAlign(buckets, step) {
    var map = {};
    (buckets || []).forEach(function (bucket) {
      var at = otelBucketStart(bucket.at, step);
      var slot = map[at] || (map[at] = { at: at, logs: 0, errors: 0 });
      slot.logs += Number(bucket.logs) || 0;
      slot.errors += Number(bucket.errors) || 0;
    });
    return map;
  }

  /** **The band a severity number falls into.** */
  function otelBand(number) {
    var value = Number(number);
    if (!isFinite(value) || value <= 0) return 'none';
    for (var i = 0; i < OTEL_BANDS.length; i++) {
      if (value >= OTEL_BANDS[i].min) return OTEL_BANDS[i].key;
    }
    return 'trace';
  }

  /** **The counts of the window, by band.** */
  function otelSeverityCounts(overview) {
    var counts = {};
    ((overview && overview.bySeverity) || []).forEach(function (row) {
      var band = otelBand(row.severity_number);
      counts[band] = (counts[band] || 0) + (Number(row.logs) || 0);
    });
    return counts;
  }

  /**
   * **The rows of the column** ⇒ ⇒ — the whole instance first ⇒ ⇒ ⇒ — and
   * then the services ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelViewRows() {
    var rows = otelServiceRows();
    var all = { id: '*', name: t('otel.viewAll'), ids: [], logs: 0, errors: 0, buckets: [] };
    rows.forEach(function (row) {
      all.ids = all.ids.concat(row.ids);
      all.logs += row.logs;
      all.errors += row.errors;
      otelMergeBuckets(all.buckets, row.buckets);
    });
    return [all].concat(rows);
  }

  /**
   * **Two sets of buckets, added up** ⇒ ⇒ — the pods of a service sit at the
   * same moments ⇒ ⇒ ⇒ — so the service's strip is the pods' strips, added
   * up ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelMergeBuckets(target, source) {
    (source || []).forEach(function (bucket) {
      var found = null;
      target.forEach(function (one) { if (one.at === bucket.at) found = one; });
      if (!found) {
        found = { at: bucket.at, logs: 0, errors: 0 };
        target.push(found);
      }
      found.logs += Number(bucket.logs) || 0;
      found.errors += Number(bucket.errors) || 0;
    });
    return target;
  }

  /** **The services of the window** — the biggest one first. */
  function otelServiceRows() {
    var names = otelResourceNames();
    var rows = [];
    var byName = {};
    // **A pod is a resource** ⇒ ⇒ — the fleet rolls and the resource changes
    // ⇒ ⇒ ⇒ — and the service is the name they share ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    (otelAllOverview().byResource || []).forEach(function (resource) {
      var meta = names[resource.resource_id] || {};
      var name = meta.name || resource.resource_id;
      var row = byName[name];
      if (!row) {
        row = byName[name] = {
          id: name,
          ids: [],
          name: name,
          kind: meta.kind || '',
          namespace: meta.namespace || '',
          version: meta.version || '',
          host: meta.host || '',
          instance: meta.instance || '',
          logs: 0,
          errors: 0,
          buckets: []
        };
        rows.push(row);
      }
      row.ids.push(resource.resource_id);
      row.logs += Number(resource.logs) || 0;
      row.errors += Number(resource.errors) || 0;
      // **The pods' buckets are at the same moments** ⇒ ⇒ — so they are
      // added up ⇒ ⇒ ⇒.
      otelMergeBuckets(row.buckets, resource.buckets);
    });
    rows.sort(function (a, b) { return b.logs - a.logs; });
    return rows;
  }

  /** **The names of the resources** — the service's name and its badges. */
  function otelResourceNames() {
    var map = {};
    ((state.otel && state.otel.resources) || []).forEach(function (resource) {
      map[resource.resource_id] = {
        name: otelAttribute(resource.attributes, 'service.name') || resource.resource_id,
        namespace: otelAttribute(resource.attributes, 'service.namespace'),
        version: otelAttribute(resource.attributes, 'service.version'),
        instance: otelAttribute(resource.attributes, 'service.instance.id'),
        host: otelAttribute(resource.attributes, 'host.name'),
        kind: resource.kind || ''
      };
    });
    return map;
  }

  /**
   * **One attribute out of a resource** — the dotted name, the value.
   *
   * **The attributes live in three maps** ⇒ ⇒ — the strings, the numbers and
   * the dates ⇒ ⇒ — and a name is looked up in all three ⇒ ⇒ ⇒.
   */
  function otelAttribute(attributes, name) {
    if (!attributes) return '';
    var maps = [
      attributes.attrs_string || attributes.attrsString,
      attributes.attrs_number || attributes.attrsNumber,
      attributes.attrs_date || attributes.attrsDate
    ];
    for (var i = 0; i < maps.length; i++) {
      var map = maps[i];
      if (!map) continue;
      if (Object.prototype.hasOwnProperty.call(map, name)) {
        var value = map[name];
        return value === null || value === undefined ? '' : String(value);
      }
    }
    return '';
  }

  /**
   * **The attributes of a row** — the dotted names, in a line.
   */
  function otelAttributes(attributes) {
    if (!attributes) return '';
    var maps = [
      attributes.attrs_string || attributes.attrsString,
      attributes.attrs_number || attributes.attrsNumber,
      attributes.attrs_date || attributes.attrsDate
    ];
    var parts = [];
    maps.forEach(function (map) {
      if (!map) return;
      Object.keys(map).sort().forEach(function (name) {
        parts.push(name + '=' + map[name]);
      });
    });
    return parts.join(' · ');
  }

  /**
   * **A moment in nanoseconds** — with the nanoseconds themselves.
   *
   * **The clock shows milliseconds; the data has nanoseconds** ⇒ ⇒ — so the
   * extra digits are kept ⇒ ⇒ (they are the difference between two records
   * in the same millisecond ⇒ ⇒) ⇒ ⇒.
   */
  /**
   * **The query as it is now** ⇒ ⇒ — the words and the conditions and the
   * ⇒ ⇒ ⇒ facet and the full text ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelCurrentQuery() {
    var parts = [];
    if (state.otelSearch) parts.push('q=' + encodeURIComponent(state.otelSearch));
    if (state.otelFilter) parts.push('filter=' + encodeURIComponent(state.otelFilter));
    if (state.otelFullText) parts.push('ft=' + encodeURIComponent(state.otelFullText));
    if (state.otelFacet && state.otelFacet.attribute) {
      parts.push('attr=' + encodeURIComponent(state.otelFacet.attribute));
    }
    return parts.join('&');
  }

  /**
   * **The searches the reader kept** ⇒ ⇒ — and they are asked for once ⇒ ⇒.
   */
  function loadOtelSaved() {
    return request('/api/otel/saved-searches').then(function (answer) {
      state.otelSaved = (answer && answer.searches) || [];
      paintOtelSaved();
    }).catch(function (error) {
      trace('✗ the saved searches: ' + errorMessage(error));
    });
  }

  /**
   * **Keep the search** ⇒ ⇒ — the name the reader gave it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelSaveSearch() {
    var name = (state.otelSavedName || '').trim();
    if (!name) return;
    var body = { name: name, query: otelCurrentQuery(), favorite: false };
    request('/api/otel/saved-searches', { method: 'POST', body: body })
      .then(function (answer) {
        state.otelSaved = (answer && answer.searches) || [];
        state.otelSavedName = '';
        paintOtelSaved();
        paintOtelFilters();
      })
      .catch(function (error) {
        trace('✗ the saved search: ' + errorMessage(error));
      });
  }

  /**
   * **The saved searches, drawn** ⇒ ⇒ — the favourites first ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
   * ⇒ ⇒ — and each one says what it is and can be taken back ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function paintOtelSaved() {
    var host = document.getElementById('sumimi-otel-saved');
    if (!host) return;
    clear(host);
    var list = state.otelSaved || [];
    if (!list.length) return;
    list.forEach(function (row) {
      var line = el('div', { class: 'otel-saved-row' + (row.favorite ? ' is-favorite' : '') }, [
        el('button', {
          type: 'button',
          class: 'otel-saved-star',
          title: t('otel.favorite'),
          text: row.favorite ? '★' : '☆',
          onclick: function () {
            var body = { name: row.name, query: row.query, favorite: !row.favorite };
            request('/api/otel/saved-searches', { method: 'POST', body: body })
              .then(function (answer) {
                state.otelSaved = (answer && answer.searches) || [];
                paintOtelSaved();
              })
              .catch(function (error) { trace('✗ the favourite: ' + errorMessage(error)); });
          }
        }),
        el('button', {
          type: 'button',
          class: 'otel-saved-name',
          text: row.name,
          title: row.query,
          onclick: function () { otelApplySaved(row); }
        }),
        el('button', {
          type: 'button',
          class: 'otel-saved-forget',
          title: t('otel.forget'),
          text: '×',
          onclick: function () {
            request('/api/otel/saved-searches?name=' + encodeURIComponent(row.name), { method: 'DELETE' })
              .then(function (answer) {
                state.otelSaved = (answer && answer.searches) || [];
                paintOtelSaved();
              })
              .catch(function (error) { trace('✗ the forgotten search: ' + errorMessage(error)); });
          }
        })
      ]);
      host.appendChild(line);
    });
  }

  /**
   * **A saved search, taken back** ⇒ ⇒ — the words and the conditions and
   * ⇒ ⇒ ⇒ the facet ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  /**
   * **What a saved search says** ⇒ ⇒ — the parts of the page it puts back ⇒
   * ⇒ ⇒.
   *
   * **The query is a text** ⇒ ⇒ — the same text the address carries ⇒ ⇒ ⇒
   * — and what it says is read out of it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelSavedParts(query) {
    var parts = { search: '', filter: '', fullText: '', attribute: '' };
    String(query || '').split('&').forEach(function (part) {
      var at = part.indexOf('=');
      if (at < 0) return;
      var name = part.slice(0, at);
      var value = decodeURIComponent(part.slice(at + 1));
      if (name === 'q') parts.search = value;
      else if (name === 'filter') parts.filter = value;
      else if (name === 'ft') parts.fullText = value;
      else if (name === 'attr') parts.attribute = value;
    });
    return parts;
  }

  function otelApplySaved(row) {
    var parts = otelSavedParts(row.query);
    state.otelSearch = parts.search;
    state.otelFilter = parts.filter;
    state.otelFullText = parts.fullText;
    if (parts.attribute) state.otelFacet.attribute = parts.attribute;
    writeHashState();
    // **The boxes say it too** ⇒ ⇒ — the filter row is built when the page
    // ⇒ ⇒ ⇒ is drawn ⇒ ⇒ ⇒ — and the reader must see what was applied ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var search = document.getElementById('sumimi-otel-search');
    if (search) search.value = state.otelSearch;
    var filter = document.getElementById('sumimi-otel-filter');
    if (filter) filter.value = state.otelFilter;
    var fullText = document.getElementById('sumimi-otel-fulltext');
    if (fullText) fullText.value = state.otelFullText;
    paintOtelFilters();
    loadOtelLogs(true);
    loadOtelFacet();
    loadOtelFullText();
  }

  /**
   * **The tail** ⇒ ⇒ — the newest rows as they come ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **The page is asked for again** ⇒ ⇒ — and the rows that are new
   * ⇒ ⇒ ⇒ go on top ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelTail(on) {
    state.otelTail = on;
    if (state.otelTailTimer) {
      window.clearInterval(state.otelTailTimer);
      state.otelTailTimer = null;
    }
    if (on) {
      // **What is already on the list is already seen** ⇒ ⇒ — and the
      // cursor starts at its newest moment ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      var seen = state.otelTailSeen = {};
      var newest = 0;
      (state.otel.logs || []).forEach(function (row) {
        seen[otelLogKey(row)] = true;
        var moment = Math.floor(Number(row.timestamp || 0) / 1000000);
        if (moment > newest) newest = moment;
      });
      state.otelTailSince = newest;
      state.otelTailTimer = window.setInterval(function () { otelTailPull(); }, 5000);
      otelTailPull();
    }
    paintOtelFilters();
    paintOtelLogs();
  }

  /**
   * **One pull of the tail** ⇒ ⇒ — the newest page ⇒ ⇒ ⇒ — and the rows
   * ⇒ ⇒ ⇒ that are not in the list yet ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelTailPull() {
    if (!state.otelTail) return Promise.resolve();
    var window = state.otel.window || rangeWindow();
    // **The tail has its own window** ⇒ ⇒ — the end is now, not the moment
    // ⇒ ⇒ ⇒ the page was loaded ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var start = state.otelTailSince || window.start;
    var path = '/api/otel/logs?startAt=' + start + '&endAt=' + Date.now() + '&limit=' + OTEL_LOG_LIMIT;
    var ids = otelViewIds(otelCurrentView());
    if (ids.length) path += '&resource=' + encodeURIComponent(ids.join(','));
    if (state.otelSearch) path += '&q=' + encodeURIComponent(state.otelSearch);
    if (state.otelFilter) path += '&filter=' + encodeURIComponent(state.otelFilter);
    return request(path).then(function (answer) {
      var rows = (answer && answer.logs) || [];
      if (!rows.length) return;
      var seen = state.otelTailSeen || (state.otelTailSeen = {});
      var folded = otelTailFold(seen, rows, state.otelTailSince);
      // **The cursor is the newest moment we have seen** ⇒ ⇒ — so the next
      // ⇒ ⇒ ⇒ pull asks only for what came after it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      if (folded.since) state.otelTailSince = folded.since;
      if (!folded.fresh.length) return;
      state.otel.logs = folded.fresh.concat(state.otel.logs || []);
      paintOtelLogs();
    }).catch(function (error) {
      trace('✗ the tail: ' + errorMessage(error));
    });
  }

  /**
   * **The tail's fold** ⇒ ⇒ — the rows that are not on the list yet ⇒ ⇒ ⇒
   * — and the cursor that goes with them ⇒ ⇒ ⇒.
   *
   * **The seen set is told** ⇒ ⇒ — and so is the cursor ⇒ ⇒ ⇒ — so the fold
   * can be tested without a page and without a clock ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelTailFold(seen, rows, since) {
    var fresh = [];
    var newest = Number(since || 0);
    (rows || []).forEach(function (row) {
      var key = otelLogKey(row);
      if (seen[key]) return;
      seen[key] = true;
      fresh.push(row);
      // **The moment of the row is nanoseconds** ⇒ ⇒ — the cursor is
      // milliseconds ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      var moment = Math.floor(Number(row.timestamp || 0) / 1000000);
      if (moment > newest) newest = moment;
    });
    return { fresh: fresh, since: newest };
  }

  /**
   * **How far the zone is off** ⇒ ⇒ — in minutes ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   *
   * **The mode is an argument** ⇒ ⇒ — and not the reader's own state ⇒ ⇒ ⇒
   * — so the arithmetic can be tested without a page ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelTimezoneOffset(mode) {
    if (mode === 'local') return -new Date().getTimezoneOffset();
    if (mode === 'utc') return 0;
    return Number(mode) || 0;
  }

  /**
   * **The moment, written out** ⇒ ⇒ — in the reader's own hours ⇒ ⇒ ⇒.
   *
   * **The offset is an argument** ⇒ ⇒ — so the same moment can be read in
   * two zones and compared ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelStamp(nanos, offsetMinutes) {
    // **The nanoseconds come as text** ⇒ ⇒ — they do not fit in a browser's
    // number ⇒ ⇒ ⇒ — and the text says the second and the fraction apart
    // ⇒ ⇒ ⇒ ⇒.
    var text = String(nanos === null || nanos === undefined ? '' : nanos);
    if (!text) return '';
    var seconds = text.length > 9 ? text.slice(0, text.length - 9) : '0';
    var fraction = text.length > 9 ? text.slice(text.length - 9) : text;
    while (fraction.length < 9) fraction = '0' + fraction;
    // **The zone the reader chose** ⇒ ⇒ — the times are his ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var offset = (Number(offsetMinutes) || 0) * 60;
    var iso = new Date((Number(seconds) + offset) * 1000).toISOString();
    return iso.slice(0, 19).replace('T', ' ') + '.' + fraction;
  }

  /** **The moment, in the reader's own hours** — the reader's zone, his hour. */
  function otelStampHere(nanos) {
    return otelStamp(nanos, otelTimezoneOffset(state.otelTimezone));
  }

  /**
   * **A moment in nanoseconds, in milliseconds** — exactly.
   *
   * ⇒ ⇒ **The milliseconds are the nanoseconds without their last six
   * digits** ⇒ ⇒ — the text says it exactly ⇒ ⇒ ⇒ — and a number would not
   * ⇒ ⇒ ⇒ (1.8 × 10¹⁸ is past 2⁵³ ⇒ ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ ⇒.
   */
  function otelMs(nanos) {
    var text = String(nanos === null || nanos === undefined ? '' : nanos);
    if (!text) return NaN;
    if (text.length > 6) return Number(text.slice(0, text.length - 6));
    return Number(text) / 1000000;
  }

  /**
   * **A moment in nanoseconds** — as the reader knows it.
   */
  function otelMoment(nanos) {
    var ms = otelMs(nanos);
    if (!isFinite(ms)) return '';
    var date = new Date(ms);
    return date.toISOString().replace('T', ' ').replace('Z', '');
  }

  /** **A string with two holes in it, filled in.** */
  function otelFormat(key, values) {
    var text = t(key);
    Object.keys(values).forEach(function (name) {
      text = text.replace('{' + name + '}', values[name]);
    });
    return text;
  }

  // --- the telemetry: the choices -------------------------------------------

  /**
   * **Choose a service** ⇒ ⇒ — or let it go when it is chosen already ⇒ ⇒.
   */
  /**
   * **Choose a view** ⇒ ⇒ — the whole instance, a service, or one of the
   * reader's own groups ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **The right side follows it** ⇒ ⇒ — the shape, the chips, the list
   * and the search ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelSelectView(id) {
    // **The view that is on screen keeps its filters** ⇒ ⇒ — they belong to
    // it ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    otelSaveViewState();
    state.otelView = id || '*';
    otelLoadViewState();
    // **The search box shows the view's own text** ⇒ ⇒ — the box is not
    // redrawn (the caret must stay where it is) ⇒ ⇒ ⇒ — so its value is
    // set here ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var input = document.getElementById('sumimi-otel-search');
    if (input) input.value = state.otelSearch;
    writeHashState();
    otelLoadScope()
      .then(function () {
        return loadOtelLogs(true);
      })
      .then(function () {
        return loadOtelMetricNames();
      })
      .then(function () {
        paintOtel();
      })
      .catch(function (error) {
        trace('✗ the telemetry: ' + errorMessage(error));
        paintOtel();
      });
  }

  /**
   * **Follow a trace** ⇒ ⇒ — the chain of one request ⇒ ⇒ ⇒ — and the list
   * becomes that chain ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelFollowTrace(id) {
    state.otelTrace = (state.otelTrace === id) ? '' : id;
    writeHashState();
    loadOtelLogs(true);
    // **The chain comes with the records** ⇒ ⇒ — the two are the same
    // question ⇒ ⇒ ⇒ — and the waterfall is under the header ⇒ ⇒ ⇒.
    otelLoadSpans();
    paintOtel();
  }

  /** **Choose a severity** ⇒ ⇒ — the chips are the facets of the list. */
  function otelToggleSeverity(min) {
    var at = state.otelSeverities.indexOf(min);
    if (at >= 0) state.otelSeverities.splice(at, 1);
    else state.otelSeverities.push(min);
    state.otelSeverities.sort(function (a, b) { return a - b; });
    writeHashState();
    loadOtelLogs(true);
    paintOtel();
  }

  /** **Let every filter go.** */
  function otelClearFilters() {
    // **The reader's own conditions go with the rest** ⇒ ⇒ — they are one
    // filter and not two ⇒ ⇒ ⇒.
    state.otelFilter = '';
    // **The view stays** ⇒ ⇒ — the filters are what go ⇒ ⇒ ⇒ — and the
    // reader goes back to the whole instance by hand ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒
    // ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    state.otelSeverities = [];
    state.otelSearch = '';
    var search = document.getElementById('sumimi-otel-search');
    if (search) search.value = '';
    var filter = document.getElementById('sumimi-otel-filter');
    if (filter) filter.value = '';
    writeHashState();
    loadOtelLogs(true);
    loadOtelFacet();
    paintOtel();
  }

  /** **How many log records the window holds** — the truth of the count. */
  function otelLogTotal() {
    var overview = otelOverview();
    // **The view's own count** ⇒ ⇒ — the pods are added up into it ⇒ ⇒ ⇒ —
    // so the foot says how many the view has, not how many the instance has
    // ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var view = otelCurrentView();
    if (view && view.services) {
      // **The view's services** ⇒ ⇒ — and their pods are added up into their
      // counts ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      var total = 0;
      otelServiceRows().forEach(function (row) {
        if (view.services.indexOf(row.id) >= 0) total += row.logs;
      });
      return total;
    }
    return Number((overview.totals || {}).logs) || 0;
  }

  // --- the telemetry: the loading --------------------------------------------

  /** **The whole page** — the shape of the window, and everything on it. */
  /**
   * **The overview, over the window the reader asked for** ⇒ ⇒ — or over the
   * window the page has learned is the telemetry's own ⇒ ⇒ ⇒.
   */
  function otelOverviewRequest(ids) {
    var window = state.otel.window || rangeWindow();
    var bucket = otelBucketMs(window);
    var path = '/api/otel/overview?startAt=' + window.start + '&endAt=' + window.end + '&bucket=' + bucket;
    // **A view is a set of pods** ⇒ ⇒ — and the pods are the resources ⇒ ⇒
    // ⇒ — so the view's shape is asked for by its pods ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if (ids && ids.length) path += '&resource=' + encodeURIComponent(ids.join(','));
    return request(path);
  }

  /**
   * **The view's own shape** ⇒ ⇒ — asked for when the view is not the whole
   * instance ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
   * ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelLoadScope() {
    var ids = otelViewIds(otelCurrentView());
    if (!ids.length) {
      // **The whole instance** ⇒ ⇒ — its overview is the view's overview ⇒ ⇒
      // ⇒ — and nothing is asked twice ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
      // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      state.otel.viewOverview = state.otel.overview;
      return Promise.resolve();
    }
    return otelOverviewRequest(ids).then(function (answer) {
      state.otel.viewOverview = answer || null;
    }).catch(function (error) {
      trace('✗ the telemetry: ' + errorMessage(error));
      state.otel.viewOverview = null;
    });
  }

  /**
   * **The telemetry's own extent** ⇒ ⇒ — measured from the buckets the
   * server sent ⇒ ⇒ ⇒ — and asked for again when it is narrower than the
   * window ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **The width follows the extent** ⇒ ⇒ — three hours of telemetry at
   * an hour a bucket is three bars ⇒ ⇒ ⇒ — and the right width for three
   * hours is five minutes ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelNarrowToExtent() {
    // **The learned window belongs to the range it was measured for** ⇒ ⇒ —
    // a different range is a different question ⇒ ⇒ ⇒.
    if (state.otel.windowRange !== state.range) {
      state.otel.window = null;
      state.otel.windowRange = state.range;
    }
    var extent = otelExtent();
    if (!extent) {
      // **An empty window cannot say where the data is** ⇒ ⇒ — so the
      // server is asked ⇒ ⇒ ⇒ — and the answer is the telemetry's own
      // extent, over the whole history ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
      // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      return otelAskExtent();
    }
    var window = state.otel.window || rangeWindow();
    var minutes = (window.end - window.start) / 60000;
    var extentMinutes = Math.max(1, (extent.end - extent.start) / 60000);
    // **The extent is the window already** ⇒ ⇒ — or it is close enough that
    // the difference is not worth another question ⇒ ⇒ ⇒.
    if (!state.otel.window && extentMinutes < minutes / 2) {
      state.otel.window = { start: extent.start, end: extent.end };
      return otelOverviewRequest(null).then(function (answer) {
        state.otel.overview = answer || null;
        return answer;
      });
    }
    return null;
  }

  /**
   * **Where the telemetry is** ⇒ ⇒ — asked of the server when the window
   * holds nothing ⇒ ⇒ ⇒ — and the page goes there ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒
   * ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   *
   * ⇒ ⇒ **The window the reader chose is not overridden** ⇒ ⇒ — only an
   * empty one is ⇒ ⇒ ⇒ — and the reader can go back with the range picker ⇒
   * ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  /**
   * **The window the reader chose** ⇒ ⇒ — the bucket they clicked ⇒ ⇒ — and
   * ⇒ ⇒ the page is drawn again for it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
   */
  function otelSetWindow(start, end) {
    var from = Number(start);
    var to = Number(end);
    if (!isFinite(from) || !isFinite(to) || to <= from) return;
    state.otel.window = { start: from, end: to };
    state.otel.windowRange = null;
    writeHashState();
    loadOtel();
  }

  function otelAskExtent() {
    if (state.otel.window) return null;
    return request('/api/otel/extent').then(function (answer) {
      var start = otelMs(answer && answer.start);
      var end = otelMs(answer && answer.end);
      if (!isFinite(start) || !isFinite(end) || end <= start) return null;
      // **A minute of room on each side** ⇒ ⇒ — the first record is not
      // exactly at the edge ⇒ ⇒ ⇒.
      var window = { start: start - 60000, end: end + 60000 };
      state.otel.window = window;
      state.otel.windowRange = state.range;
      return otelOverviewRequest(null).then(function (again) {
        state.otel.overview = again || null;
        return again;
      });
    }).catch(function (error) {
      trace('✗ the extent: ' + errorMessage(error));
      return null;
    });
  }

  function loadOtel() {
    loadOtelSaved();
    var shapeless = false;
    state.otel.loading = true;
    return otelOverviewRequest(null)
      .then(function (answer) {
        state.otel.overview = answer || null;
        // **And the wall is drawn on the telemetry's own extent** ⇒ ⇒ — a
        // window of seven days with three hours of telemetry in it is a wall
        // with a sliver on it ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ So the extent is
        // measured and asked for again ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        return otelNarrowToExtent();
      })
      .catch(function (error) {
        // **The server's endpoint may not be there yet** ⇒ ⇒ — the rest of
        // the page is still asked for ⇒ ⇒ ⇒ (only the shape is missing ⇒ ⇒).
        trace('✗ the telemetry: ' + errorMessage(error));
        shapeless = true;
      })
      .then(function () {
        return loadOtelResources();
      })
      .then(function () {
        // **The view's own shape** ⇒ ⇒ — the whole instance's overview is
        // the column on the left ⇒ ⇒ ⇒ — and the view's is what the right
        // side draws ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
        // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        return otelLoadScope();
      })
      .then(function () {
        // **A reader who is reading is left alone** ⇒ ⇒ — the poll refreshes
        // the wall ⇒ ⇒ — and the list under their eyes stays as it is ⇒ ⇒
        // ⇒ (the log list is a long scroll ⇒ ⇒ — and being sent back to the
        // top every thirty seconds is the worst thing a log list can do ⇒ ⇒
        // ⇒) ⇒ ⇒ ⇒.
        var list = document.querySelector('.otel-log-list');
        if (list && list.scrollTop > 40) return null;
        return loadOtelLogs(true);
      })
      .then(function () {
        // **The chain of the trace that is being followed** ⇒ ⇒ — it comes
        // with the page when the address names a trace ⇒ ⇒ ⇒.
        return otelLoadSpans();
      })
      .then(function () {
        return loadOtelMetricNames();
      })
      .then(function () {
        // **The facet and the chains** ⇒ ⇒ — they are the page's own
        // questions ⇒ ⇒ ⇒ — and they are asked for with it ⇒ ⇒ ⇒.
        return loadOtelFacet();
      })
      .then(function () {
        return loadOtelTraces();
      })
      .then(function () {
        state.otel.loading = false;
        if (shapeless) otelUseFixture();
        paintOtel();
      })
      .catch(function (error) {
        trace('✗ the telemetry: ' + errorMessage(error));
        state.otel.loading = false;
        if (shapeless) otelUseFixture();
        paintOtel();
      });
  }

  /** **The resources** — the names are looked up in them. */
  function loadOtelResources() {
    return request('/api/otel/resources').then(function (answer) {
      state.otel.resources = (answer && answer.resources) || [];
    }).catch(function (error) {
      trace('✗ the resources: ' + errorMessage(error));
      state.otel.resources = [];
    });
  }

  /** **The log records** — the newest first, and the cursor for the next page. */
  function loadOtelLogs(reset) {
    // **A new question starts at the top** ⇒ ⇒ — the list is asked for
    // again from the beginning ⇒ ⇒ ⇒.
    if (reset) otelLogScrollReset = true;
    var window = state.otel.window || rangeWindow();
    var path = '/api/otel/logs?startAt=' + window.start + '&endAt=' + window.end + '&limit=' + OTEL_LOG_LIMIT;
    // **The view is a set of pods** ⇒ ⇒ — and the pods are the resources
    // ⇒ ⇒ ⇒ — so the filter asks for all of them ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    var ids = otelViewIds(otelCurrentView());
    if (ids.length) path += '&resource=' + encodeURIComponent(ids.join(','));
    // **One trace** ⇒ ⇒ — the records of one request's chain ⇒ ⇒ ⇒ ⇒ ⇒
    // **⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    if (state.otelTrace) path += '&trace=' + encodeURIComponent(state.otelTrace);
    if (state.otelSeverities.length) {
      // **The bands are four numbers wide** ⇒ ⇒ — and the chosen ones are
      // sent as the numbers they stand for ⇒ ⇒ ⇒ — because a range would
      // bring the bands in between along with it ⇒ ⇒ ⇒ ⇒.
      var numbers = [];
      state.otelSeverities.forEach(function (min) {
        OTEL_BANDS.forEach(function (band) {
          if (band.min !== min) return;
          for (var number = band.min; number <= band.max; number++) numbers.push(number);
        });
      });
      path += '&severities=' + numbers.join(',');
    }
    if (state.otelSearch) path += '&q=' + encodeURIComponent(state.otelSearch);
    // **The reader's own conditions** ⇒ ⇒ — the filter's own language ⇒ ⇒
    // ⇒ — and the server says what is wrong with it when it cannot be read
    // ⇒ ⇒ ⇒.
    if (state.otelFilter) path += '&filter=' + encodeURIComponent(state.otelFilter);
    if (!reset && state.otel.next) path += '&before=' + state.otel.next;

    return request(path).then(function (answer) {
      var rows = (answer && answer.logs) || [];
      state.otel.logs = reset ? rows : (state.otel.logs || []).concat(rows);
      var next = answer ? answer.next : null;
      state.otel.next = (next === null || next === undefined) ? null : next;
      paintOtelLogs();
      // **The trace's own summary** ⇒ ⇒ — it is made of the records that
      // just arrived ⇒ ⇒ ⇒ — so it is drawn with them ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒
      // ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
      otelTraceHeader();
    }).catch(function (error) {
      trace('✗ the logs: ' + errorMessage(error));
      if (reset) {
        state.otel.logs = [];
        state.otel.next = null;
      }
      paintOtelLogs();
      otelTraceHeader();
    });
  }

  /**
   * **The facet** — the values of one attribute, and their counts.
   *
   * ⇒ ⇒ **The reader's own conditions narrow it too** ⇒ ⇒ — the facet is
   * asked the same question as the page of records ⇒ ⇒ ⇒.
   */
  function loadOtelFacet() {
    var window = state.otel.window || rangeWindow();
    var path = '/api/otel/facet?signal=logs&attribute=' +
      encodeURIComponent(state.otelFacet.attribute) +
      '&startAt=' + window.start + '&endAt=' + window.end + '&limit=20';
    if (state.otelFilter) path += '&filter=' + encodeURIComponent(state.otelFilter);
    return request(path).then(function (answer) {
      state.otelFacet.values = (answer && answer.values) || [];
      if (answer && answer.attributes) state.otelFacet.attributes = answer.attributes;
      paintOtelFacet();
    }).catch(function (error) {
      trace('✗ the facet: ' + errorMessage(error));
      state.otelFacet.values = [];
      paintOtelFacet();
    });
  }

  /**
   * **The comparison** — the values of one attribute, and what changed.
   *
   * ⇒ ⇒ **The window before is the one just before** ⇒ ⇒ — just as long ⇒ ⇒
   * ⇒ — and the reader may name another one ⇒ ⇒ ⇒.
   */
  function loadOtelCompare() {
    var window = state.otel.window || rangeWindow();
    var path = '/api/otel/compare?signal=logs&attribute=' +
      encodeURIComponent(state.otelFacet.attribute) +
      '&startAt=' + window.start + '&endAt=' + window.end;
    if (state.otelFilter) path += '&filter=' + encodeURIComponent(state.otelFilter);
    return request(path).then(function (answer) {
      state.otelCompare = (answer && answer.values) || [];
      paintOtelFacet();
    }).catch(function (error) {
      trace('✗ the comparison: ' + errorMessage(error));
    });
  }

  /**
   * **The chains of the window** — the trace search.
   *
   * ⇒ ⇒ **The reader does not have to know the trace's id** ⇒ ⇒ — that is
   * the point of the search ⇒ ⇒ ⇒.
   */
  function loadOtelTraces() {
    var window = state.otel.window || rangeWindow();
    var path = '/api/otel/traces?startAt=' + window.start + '&endAt=' + window.end + '&limit=50';
    if (state.otelFilter) path += '&filter=' + encodeURIComponent(state.otelFilter);
    return request(path).then(function (answer) {
      state.otelTraces = (answer && answer.traces) || [];
      paintOtelTraces();
    }).catch(function (error) {
      trace('✗ the chains: ' + errorMessage(error));
      state.otelTraces = [];
      paintOtelTraces();
    });
  }

  /**
   * **The spans of the trace** ⇒ ⇒ — the chain itself ⇒ ⇒ ⇒ — and they are
   * asked for only when the trace changes ⇒ ⇒ (the list of records is asked
   * for again and again, the chain is not) ⇒ ⇒ ⇒.
   */
  function otelLoadSpans() {
    var trace = state.otelTrace;
    if (!trace) {
      state.otel.spans = [];
      state.otel.spansTrace = '';
      otelTraceHeader();
      return Promise.resolve();
    }
    if (state.otel.spansTrace === trace) {
      otelTraceHeader();
      return Promise.resolve();
    }
    state.otel.spansTrace = trace;
    var path = '/api/otel/spans?trace=' + encodeURIComponent(trace) + '&limit=500';
    return request(path).then(function (answer) {
      // **The trace may have changed while the answer was on the way** ⇒ ⇒
      // — so the answer is only taken when it is the one that was asked for
      // ⇒ ⇒ ⇒.
      if (state.otelTrace !== trace) return;
      state.otel.spans = (answer && answer.spans) || [];
      otelTraceHeader();
      paintOtelWaterfall();
    }).catch(function (error) {
      trace('✗ the spans: ' + errorMessage(error));
      if (state.otelTrace !== trace) return;
      state.otel.spans = [];
      otelTraceHeader();
      paintOtelWaterfall();
    });
  }

  /** **The metric names of the window** — and then the chosen one's series. */
  function loadOtelMetricNames() {
    var window = state.otel.window || rangeWindow();
    return request('/api/otel/metric-names?startAt=' + window.start + '&endAt=' + window.end)
      .then(function (answer) {
        state.otel.metricNames = (answer && answer.names) || [];
        if (!state.otelMetric && state.otel.metricNames.length) {
          state.otelMetric = state.otel.metricNames[0].name;
        }
        return loadOtelSeries();
      })
      .catch(function (error) {
        trace('✗ the metric names: ' + errorMessage(error));
        state.otel.metricNames = [];
        return loadOtelSeries();
      });
  }

  /** **The series of the chosen metric.** */
  function loadOtelSeries() {
    if (!state.otelMetric) {
      state.otel.series = null;
      paintOtelMetrics();
      return Promise.resolve();
    }
    var window = state.otel.window || rangeWindow();
    var path = '/api/otel/series?startAt=' + window.start + '&endAt=' + window.end +
      '&bucket=' + otelBucketMs(window) + '&name=' + encodeURIComponent(state.otelMetric);
    if (state.otelGroupBy) path += '&groupBy=' + encodeURIComponent(state.otelGroupBy);
    return request(path).then(function (answer) {
      state.otel.series = answer || null;
      paintOtelMetrics();
    }).catch(function (error) {
      trace('✗ the metric series: ' + errorMessage(error));
      state.otel.series = null;
      paintOtelMetrics();
    });
  }

  // --- the telemetry: the fixture --------------------------------------------

  /** **Take the fixture** — the server's shapes, in miniature. */
  function otelUseFixture() {
    if (!OTEL_FIXTURE_ENABLED) {
      state.otel.overview = null;
      state.otel.resources = [];
      state.otel.logs = [];
      state.otel.metricNames = [];
      state.otel.series = null;
      return;
    }
    var fixture = otelFixture();

    // **The real resources have their own ids** ⇒ ⇒ — the fixture's ones
    // become them ⇒ ⇒ ⇒ (so the page says the names the instance knows ⇒ ⇒
    // and the cards and the rows agree about which service they are ⇒ ⇒).
    var real = state.otel.resources || [];
    if (real.length) {
      var map = {};
      fixture.resources.forEach(function (resource, index) {
        var target = real[index];
        if (!target) return;
        map[resource.resource_id] = target.resource_id;
        resource.resource_id = target.resource_id;
      });
      fixture.overview.byResource.forEach(function (row) {
        if (map[row.resource_id]) row.resource_id = map[row.resource_id];
      });
      fixture.logs.forEach(function (log) {
        if (map[log.resource_id]) log.resource_id = map[log.resource_id];
      });
      (fixture.series.series || []).forEach(function (row) {
        if (map[row.resource_id]) row.resource_id = map[row.resource_id];
      });
    }

    // **The shape is the fixture's** ⇒ ⇒ — it is the one thing that failed ⇒ ⇒
    // — and the rest is kept when the server answered it ⇒ ⇒ ⇒.
    state.otel.overview = fixture.overview;
    if (!state.otel.resources.length) state.otel.resources = fixture.resources;
    if (!state.otel.logs.length) state.otel.logs = fixture.logs;
    if (!state.otel.metricNames.length) state.otel.metricNames = fixture.metricNames;
    if (!state.otel.series) state.otel.series = fixture.series;
    if (!state.otelMetric && state.otel.metricNames.length) {
      state.otelMetric = state.otel.metricNames[0].name;
    }
  }

  /** **The fixture itself** — the shapes the server answers with. */
  function otelFixture() {
    var now = Math.floor(Date.now() / 60000) * 60000;
    var minute = 60000;

    var resources = [
      {
        resource_id: 'res-checkout',
        kind: 'host',
        schema_url: 'https://opentelemetry.io/schemas/1.24.0',
        attributes: {
          attrs_string: {
            'service.name': 'checkout',
            'service.namespace': 'shop',
            'service.version': '1.4.2',
            'service.instance.id': 'checkout-7c9f',
            'host.name': 'node-a3'
          },
          attrs_number: { 'host.cpu.count': 8 },
          attrs_date: {}
        }
      },
      {
        resource_id: 'res-payments',
        kind: 'host',
        schema_url: 'https://opentelemetry.io/schemas/1.24.0',
        attributes: {
          attrs_string: {
            'service.name': 'payments',
            'service.namespace': 'shop',
            'service.version': '2.0.0',
            'service.instance.id': 'payments-1b2d',
            'host.name': 'node-b1'
          },
          attrs_number: {},
          attrs_date: {}
        }
      },
      {
        resource_id: 'res-edge',
        kind: 'host',
        schema_url: 'https://opentelemetry.io/schemas/1.24.0',
        attributes: {
          attrs_string: {
            'service.name': 'edge-proxy',
            'service.namespace': 'edge',
            'service.version': '0.9.1',
            'host.name': 'edge-01'
          },
          attrs_number: {},
          attrs_date: {}
        }
      }
    ];

    var templates = [
      { r: 'res-payments', sev: 21, text: 'FATAL', body: 'the ledger: the settlement thread died, the queue is not drained', state: 'running', from: 'running', to: 'stopped', comment: 'the pod was killed while it wrote' },
      { r: 'res-checkout', sev: 17, text: 'ERROR', body: 'payment declined: the issuer did not answer in 800 ms', state: 'pending', from: 'authorized', to: 'declined', comment: '' },
      { r: 'res-checkout', sev: 17, text: 'ERROR', body: 'the cart write failed: the database refused the row', state: 'pending', from: 'created', to: 'failed', comment: '' },
      { r: 'res-payments', sev: 17, text: 'ERROR', body: 'the webhook could not be delivered: the connection was reset', state: 'sending', from: 'sending', to: 'failed', comment: '' },
      { r: 'res-edge', sev: 13, text: 'WARN', body: 'the upstream answered slowly: 1420 ms', state: 'serving', from: 'serving', to: 'degraded', comment: '' },
      { r: 'res-edge', sev: 13, text: 'WARN', body: 'the circuit breaker is half open', state: 'degraded', from: 'degraded', to: 'half-open', comment: '' },
      { r: 'res-checkout', sev: 13, text: 'WARN', body: 'the cart is nearly full: 96 %', state: 'serving', from: 'serving', to: 'serving', comment: '' },
      { r: 'res-checkout', sev: 9, text: 'INFO', body: 'the order was accepted', state: 'accepted', from: 'created', to: 'accepted', comment: '' },
      { r: 'res-payments', sev: 9, text: 'INFO', body: 'the settlement batch finished: 412 orders', state: 'settled', from: 'running', to: 'settled', comment: '' },
      { r: 'res-edge', sev: 9, text: 'INFO', body: 'the certificate was renewed', state: 'serving', from: 'serving', to: 'serving', comment: '' },
      { r: 'res-checkout', sev: 9, text: 'INFO', body: 'the cache was warmed', state: 'serving', from: 'starting', to: 'serving', comment: '' },
      { r: 'res-payments', sev: 5, text: 'DEBUG', body: 'the ledger replayed 12 entries', state: 'replaying', from: 'replaying', to: 'replaying', comment: '' }
    ];

    var logs = templates.map(function (row, index) {
      var at = (now - (index + 1) * 47) * 1000000;
      return {
        resource_id: row.r,
        scope_name: 'sumimi.demo',
        scope_version: '1.0.0',
        timestamp: at,
        observed_timestamp: at + 1200,
        severity_number: row.sev,
        severity_text: row.text,
        body: row.body,
        trace_id: '5b8efff798038103d269b633813fc60c',
        span_id: 'eee19b7ec3c1b174',
        flags: 1,
        state: row.state,
        state_from: row.from,
        state_to: row.to,
        comment: row.comment,
        attributes: {
          attrs_string: { 'http.method': 'POST', 'http.route': '/v1/checkout', 'user.id': 'u-2041' },
          attrs_number: { 'http.status_code': 502, 'http.response.body.size': 184 },
          attrs_date: {}
        }
      };
    });

    var volumes = [
      { id: 'res-checkout', base: 320, errors: 6 },
      { id: 'res-payments', base: 180, errors: 9 },
      { id: 'res-edge', base: 560, errors: 2 }
    ];
    var byResource = [];
    var totalLogs = 0;
    var totalErrors = 0;
    volumes.forEach(function (volume) {
      var buckets = [];
      var count = 0;
      var errors = 0;
      for (var i = 29; i >= 0; i--) {
        var at = now - i * minute;
        var logs2 = volume.base + ((i * 7) % 13);
        var errs = i % 7 === 0 ? volume.errors : (i % 11 === 0 ? 1 : 0);
        buckets.push({ at: at * 1000000, logs: logs2, errors: errs });
        count += logs2;
        errors += errs;
      }
      totalLogs += count;
      totalErrors += errors;
      byResource.push({ resource_id: volume.id, logs: count, errors: errors, buckets: buckets });
    });

    var overview = {
      window: { start: now - 30 * minute, end: now },
      bucket: minute,
      totals: { logs: totalLogs, errors: totalErrors, resources: resources.length },
      byResource: byResource,
      bySeverity: [
        { severity_number: 21, severity_text: 'FATAL', logs: 12 },
        { severity_number: 17, severity_text: 'ERROR', logs: 380 },
        { severity_number: 13, severity_text: 'WARN', logs: 3400 },
        { severity_number: 9, severity_text: 'INFO', logs: 28000 },
        { severity_number: 5, severity_text: 'DEBUG', logs: 900 }
      ]
    };

    var metricNames = [
      { name: 'http.server.duration', kind: 'histogram', unit: 'ms', points: 1200, resources: 3 },
      { name: 'http.server.active_requests', kind: 'gauge', unit: '1', points: 900, resources: 2 },
      { name: 'system.cpu.time', kind: 'sum', unit: 's', points: 3600, resources: 3 }
    ];

    return {
      overview: overview,
      resources: resources,
      logs: logs,
      metricNames: metricNames,
      series: {
        name: 'http.server.duration',
        unit: 'ms',
        kind: 'histogram',
        series: [
          { key: 'checkout', resource_id: 'res-checkout', buckets: otelFixtureBuckets(now, minute, 30, 180, 900, 42) },
          { key: 'payments', resource_id: 'res-payments', buckets: otelFixtureBuckets(now, minute, 30, 240, 1800, 96) }
        ]
      }
    };
  }

  /** **One metric's buckets** — the fixture's own. */
  function otelFixtureBuckets(now, minute, count, base, span, seed) {
    var out = [];
    for (var i = count - 1; i >= 0; i--) {
      var at = now - i * minute;
      var points = base + ((i * 11) % 17);
      var middle = span / 2 + ((i * seed) % 13);
      out.push({
        at: at * 1000000,
        count: points,
        sum: points * middle,
        min: Math.round(span / 4),
        max: Math.round(middle + 20)
      });
    }
    return out;
  }

  /**
   * The way to add one — **a name and an address.**
   *
   * **The uptime has its own way in** ⇒ ⇒ ⇒ (it was a gear on the website's
   * page ⇒ ⇒ ⇒ — and the uptime is not about websites ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   */

  /**
   * **The badges of one monitor** — its kind, its rhythm, its tags.
   *
   * **Kuma's words** ⇒ ⇒ — the kind of monitor, the heartbeat interval, the
   * tags it is filed under ⇒ ⇒.
   */
  /**
   * **Stop watching it?** — the question, in the card's own row.
   *
   * **A monitor is not a button** — one click takes it away, and its history
   * stops being reachable from the page. So it asks first.
   */

  /**
   * **Change one monitor** — the pause, the window, the knobs.
   *
   * The server keeps the rules and the control in one text, and it merges
   * what comes in, so the page only sends what it changes.
   */

  /**
   * **The events of one monitor** — a run of down, and the up that ended it.
   *
   * **The last one is the one that is read** — the reader wants to know how
   * long the last outage was, and whether it is still going.
   */

  /** **When a moment was** — in words a reader can read. */

  /** **How long a moment lasted** — in words a reader can read. */

  /**
   * **The availability as it is written** — and **nothing checked yet is not
   * zero per cent**, it is nothing said yet.
   */

  /**
   * **Is a window over this monitor right now?** — the server says so (its
   * own clock), and the page reads it.
   */


  /** The servers that are watched, and how they are. */

  /** Draw the list. */

  /**
   * **The level on screen** — the global, or the summary that is chosen.
   *
   * **The numbers are the server's** — the global's and each summary's are
   * computed there, so the page draws the same shape at every level.
   */

  /**
   * **The shape of the level** — the big number, the bar, and the facts.
   *
   * **Every level has one** — the global's, and each summary's — so the
   * reader sees the level he is on, not just the things under it.
   */

  /**
   * **The view column** — the global first, then the summaries.
   *
   * **The chosen one says so with the accent** — the accent says it before
   * the reader reads a word.
   */

  /**
   * **Open a monitor's own page** — `/uptime/<id>`. The bar on the left stays
   * (Kuma's shape: the monitor's page is beside the list, not instead of it).
   */

  /**
   * **Go to another view** — the filters of the one we leave are kept, and
   * the ones of the one we arrive at come back.
   */

  /**
   * **The groups a target can go under** — the ones that hold other targets.
   */

  /**
   * **The views** — the global first, then the summaries.
   *
   * **The global is the root** — it is the summary of everything that is
   * watched, and the summaries are the trees under it (the otel page's
   * shape, mneme#476).
   */

  /**
   * **The members of a view** — the targets it holds.
   *
   * **The global holds them all** — every monitored object is in it, and the
   * summaries are among them (each one is a way into its own view).
   */

  /**
   * **The view's own filters** — the state and the tag belong to the view
   * the reader was on, and they are there when they come back.
   */


  /**
   * **The heartbeat bar** — Kuma's shape, drawn in the DOM.
   *
   * The spec is Kuma's: the segments are ten by thirty when there are few of
   * them and five by sixteen when there are many, there is a two-pixel hover
   * area on each side of a segment, the hovered one grows by half again, and
   * the colours are up · down · pending · no data (grey).
   *
   * **The canvas is not copied** — the DOM draws the same rounded rectangles,
   * and the tooltips, the focus and the keyboard come for free.
   *
   * **It is one focusable thing** (like Kuma's canvas) ⇒ ⇒ — the arrow keys
   * move the cursor along it ⇒ ⇒ — because ninety focus stops would make the
   * page unusable ⇒ ⇒.
   */

  /** What the bar covers — **the window, in words.** */

  /** One server: what it is, and how it is. */

  /**
   * The self-check's own refresh: **the numbers, and the curve.**
   *
   * **The page is not rebuilt** ⇒ ⇒ ⇒ (a wall that flickers every thirty
   * seconds is a wall nobody reads ⇒ ⇒ ⇒).
   */
  function refreshStatus() {
    paintStatus();
    drawSamples();
  }

  /**
   * The space each website takes — **as bars, biggest first.**
   *
   * **It is a chart and not a table** ⇒ ⇒ ⇒ (the reader wants to see who is
   * big ⇒ ⇒ ⇒ — and a list of numbers is a shape the eye has to build
   * itself ⇒ ⇒ ⇒) ⇒ ⇒ ⇒. **Each bar is a share of the whole** ⇒ ⇒ ⇒ (and
   * the share is written out ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — **and the hot and the cold are
   * stacked in it** ⇒ ⇒ ⇒ (so the reader sees which of the two the site is
   * made of ⇒ ⇒ ⇒) ⇒ ⇒ ⇒. **The last row is the total** ⇒ ⇒ ⇒ (nobody adds
   * up nine rows in their head ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   *
   * @param {Array} sizes  the websites, biggest first
   * @param {object} disk  the disk the data is on
   * @returns {HTMLElement}
   */
  function spaceChart(sizes, disk) {
    var total = 0;
    var hot = 0;
    sizes.forEach(function (site) {
      total += site.total || 0;
      hot += site.hot || 0;
    });
    var cold = total - hot;

    var rows = sizes.map(function (site) {
      var website = findWebsite(site.id);
      var name = website ? (website.name || website.domain || website.id) : site.id;
      return spaceRow(name, site.total, site.hot, site.cold, total);
    });

    // **The total** ⇒ ⇒ (the reader asked for it ⇒ ⇒ — and the sum of the
    // rows is a number nobody can add up in their head ⇒ ⇒) ⇒ ⇒.
    rows.push(spaceRow(t('health.spaceTotal'), total, hot, cold, total, true));

    // **How much of the disk this is** ⇒ ⇒ (the disk is the machine's ⇒ ⇒ —
    // and the reader is the one who pays for it ⇒ ⇒ — so the page says how
    // much of it is this ⇒ ⇒) ⇒ ⇒.
    var note = '';
    if (disk.total && total) {
      note = say('health.dataShare', {
        share: ((total / disk.total) * 100).toFixed(3) + '%',
        size: bytes(disk.total)
      });
    }

    return el('div', { class: 'status-card' }, [
      el('h3', { class: 'card-title' }, [
        el('span', { text: t('health.spaceUsed') }),
        note ? el('span', { class: 'card-note', text: note }) : null
      ]),
      el('div', { class: 'space-chart' }, rows),
      el('div', { class: 'health-legend' }, [
        el('span', { class: 'health-legend-item is-hot' }, [
          el('i'), el('span', { text: t('health.hot') })
        ]),
        el('span', { class: 'health-legend-item is-cold' }, [
          el('i'), el('span', { text: t('health.cold') })
        ])
      ])
    ]);
  }

  /** One bar of the space chart. */
  function spaceRow(name, total, hot, cold, whole, isTotal) {
    var share = whole ? (total / whole) * 100 : 0;
    var hotShare = total ? (hot / total) * 100 : 0;
    return el('div', { class: 'space-row' + (isTotal ? ' is-total' : '') }, [
      el('span', { class: 'space-name', text: name, title: name }),
      el('span', { class: 'space-bar' }, [
        el('span', { class: 'space-fill', style: 'width:' + share + '%' }, [
          el('span', { class: 'is-hot', style: 'width:' + hotShare + '%' }),
          el('span', { class: 'is-cold', style: 'width:' + (100 - hotShare) + '%' })
        ])
      ]),
      el('span', { class: 'space-size', text: bytes(total) }),
      el('span', { class: 'space-share', text: share.toFixed(1) + '%' })
    ]);
  }

  /** A string with named holes in it, filled in. */
  function say(key, values) {
    var text = t(key);
    Object.keys(values).forEach(function (name) {
      text = text.split('{' + name + '}').join(String(values[name]));
    });
    return text;
  }

  /** The window the self-check shows. */
  function healthRange() {
    for (var i = 0; i < HEALTH_RANGES.length; i++) {
      if (HEALTH_RANGES[i].id === state.statusRange) return HEALTH_RANGES[i];
    }
    return HEALTH_RANGES[1];
  }

  /**
   * The numbers on the screen, from the answer the instance gave.
   *
   * **The page is not rebuilt** ⇒ ⇒ ⇒ (the refresh used to redraw the whole
   * screen every thirty seconds ⇒ ⇒ ⇒ — and a screen that flickers is a
   * screen nobody reads ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   */
  function paintStatus() {
    var status = state.status || {};
    var disk = status.disk || {};
    var memory = status.memory || {};
    var load = status.load || {};
    var writer = status.writer || {};
    var thresholds = status.thresholds || { diskPercent: 30, memoryPercent: 80 };

    // **The disk is how full it is** ⇒ ⇒ (the real value ⇒ ⇒ — not a
    // percentage of it ⇒ ⇒ — and the bar is the same number the curve
    // draws ⇒ ⇒) ⇒ ⇒. **The room left is in the note** ⇒ ⇒ (it is the other
    // half of the same fact ⇒ ⇒) ⇒ ⇒.
    var diskUsed = disk.total ? (disk.total - (disk.free || 0)) : null;
    var diskPercent = disk.total ? Math.round((diskUsed / disk.total) * 100) : null;
    paintGauge('sumimi-gauge-disk', bytes(diskUsed), diskPercent,
      t('health.of') + ' ' + bytes(disk.total) + ' · ' + t('health.free') + ' ' + bytes(disk.free),
      diskPercent !== null && diskPercent >= 100 - thresholds.diskPercent);

    // **The memory is against its budget** ⇒ ⇒ (the limit the machine was
    // given ⇒ ⇒ — without one it is the memory of the whole machine ⇒ ⇒,
    // and a bar against that says nothing ⇒ ⇒) ⇒ ⇒.
    var budget = memory.budget === true;
    paintGauge('sumimi-gauge-memory', bytes(memory.rss), budget ? memory.percent : null,
      budget
        ? t('health.of') + ' ' + bytes(memory.limit)
        : t('health.machineMemory') + ' ' + bytes(memory.limit),
      budget && memory.percent !== null && memory.percent >= thresholds.memoryPercent);

    // **The load is a number of cores** ⇒ ⇒ (not a percentage of them ⇒ ⇒ —
    // a load average counts the tasks waiting for the machine ⇒ ⇒, so "16 of
    // 16 cores" is what it means ⇒ ⇒) ⇒ ⇒.
    var busy = (load.one === null || load.one === undefined) ? null : load.one.toFixed(2);
    paintGauge('sumimi-gauge-load', busy === null ? '—' : busy,
      busy === null || !load.cores ? null : Math.min(100, Math.round((load.one / load.cores) * 100)),
      busy === null ? '—' : busy + ' ' + t('health.of') + ' ' + (load.cores || '?') + t('health.cores'),
      false);

    // **The writer's numbers** ⇒ ⇒ (the queue is a level ⇒ ⇒; the drops and
    // the batches are counted since the start ⇒ ⇒ — and the card says so ⇒ ⇒).
    paintText('sumimi-writer-queued', num(writer.queued));
    paintText('sumimi-writer-dropped', num(writer.dropped), !!writer.dropped);
    paintText('sumimi-writer-batches', num(writer.flushes));
    paintText('sumimi-writer-p99', num(writer.p99Ms) + ' ms');

    // **The events this window lost** ⇒ ⇒ (the count since the start is a
    // number that only grows ⇒ ⇒ — the window's own loss is the difference
    // between the first sample and the last ⇒ ⇒) ⇒ ⇒.
    var lost = periodDrops(state.statusSamples);
    paintText('sumimi-writer-dropped-period', num(lost), lost > 0);

    paintVerdict(healthVerdict(state.statusSamples));
  }

  /** Put one number on the screen. */
  function paintGauge(id, display, percent, note, low) {
    var box = document.getElementById(id);
    if (!box) return;
    var value = box.querySelector('.gauge-value');
    if (value) value.textContent = display === null || display === undefined ? '—' : String(display);
    var bar = box.querySelector('.gauge-bar span');
    if (bar) {
      bar.style.width = (percent === null || percent === undefined
        ? 0
        : Math.max(0, Math.min(100, percent))) + '%';
    }
    // **A bar without a share to show is not a bar** ⇒ ⇒ (the memory against
    // the memory of a whole machine ⇒ ⇒ — a bar at a fraction of a percent
    // says nothing ⇒ ⇒) ⇒ ⇒.
    var track = box.querySelector('.gauge-bar');
    if (track) {
      track.style.display = (percent === null || percent === undefined) ? 'none' : '';
    }
    var noteNode = box.querySelector('.gauge-note');
    if (noteNode) noteNode.textContent = note;
    box.classList.toggle('is-low', !!low);
  }

  /** Put one number on the screen. */
  function paintText(id, text, bad) {
    var node = document.getElementById(id);
    if (!node) return;
    node.textContent = text;
    node.classList.toggle('is-bad', !!bad);
  }

  /**
   * The one line that says whether the instance is all right.
   *
   * **It concludes** ⇒ ⇒ (the page describes the machine ⇒ ⇒ — and the
   * reader came to know whether it needs attention ⇒ ⇒) ⇒ ⇒ — **and it
   * states, it does not predict** ⇒ ⇒ ⇒ (a forecast was made from the
   * slope of the free space over the window ⇒ ⇒ ⇒ — and the slope was one
   * burst in an hour ⇒ ⇒ ⇒, and the number changed with the window the
   * reader had picked ⇒ ⇒ ⇒: eight days, thirteen days, twenty-two days,
   * for one machine at one moment ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   *
   * @param {Array} [samples]  the samples of the window, when they are here
   * @returns {object}  `{ text, kind }`
   */
  function healthVerdict(samples) {
    var status = state.status || {};
    var warnings = status.warnings || [];

    if (state.statusError) {
      return { text: t('health.cannotRead') + ' ' + state.statusError, kind: 'is-bad' };
    }

    // **The events this window lost** ⇒ ⇒ (the samples carry the count
    // since the start ⇒ ⇒ — so the difference between the first and the
    // last is what the window lost ⇒ ⇒) ⇒ ⇒.
    var dropped = periodDrops(samples);
    if (dropped > 0) {
      return { text: tp('health.verdictDropped', num(dropped)), kind: 'is-bad' };
    }

    if (warnings.length) {
      return { text: t('health.verdictAttention'), kind: 'is-warn' };
    }
    return { text: t('health.verdictOk'), kind: 'is-ok' };
  }

  /** Write the verdict on the screen. */
  function paintVerdict(verdict) {
    var node = document.getElementById('sumimi-verdict');
    if (!node || !verdict) return;
    node.textContent = verdict.text;
    node.className = 'verdict ' + verdict.kind;
  }

  /** The events the window lost. */
  function periodDrops(samples) {
    if (!samples || samples.length < 2) return 0;
    var first = Number(samples[0].dropped) || 0;
    var last = Number(samples[samples.length - 1].dropped) || 0;
    return Math.max(0, last - first);
  }

  /**
   * How much of the window there is samples for.
   *
   * **The tab says a window and the chart draws what is there** ⇒ ⇒ ⇒ (an
   * instance that started two days ago has no month of samples ⇒ ⇒ ⇒ — and
   * the tab said thirty days ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   *
   * @param {Array} samples
   */
  function paintSpan(samples) {
    var node = document.getElementById('sumimi-status-span');
    if (!node) return;
    if (!samples || samples.length < 2) {
      node.textContent = '';
      return;
    }
    var hours = (Number(samples[samples.length - 1].moment) - Number(samples[0].moment)) / 3600;
    var wanted = healthRange().minutes / 60;
    if (!(hours > 0) || hours >= wanted * 0.9) {
      node.textContent = '';
      return;
    }
    node.textContent = '· ' + tp('health.dataSoFar', spanText(hours));
  }

  /** How long a stretch of time is, in words. */
  function spanText(hours) {
    if (hours < 1) return Math.max(1, Math.round(hours * 60)) + ' ' + t('health.minutes');
    if (hours < 48) return Math.round(hours) + ' ' + t('health.hours');
    return Math.round(hours / 24) + ' ' + t('health.days');
  }

  /**
   * One gauge: a number, a bar, and what it means.
   */
  function gauge(label, display, percent, note, low, id) {
    return el('div', { class: 'gauge' + (low ? ' is-low' : ''), id: id }, [
      el('p', { class: 'tv-label', text: label }),
      el('p', { class: 'gauge-value', text: display === null || display === undefined ? '—' : String(display) }),
      el('span', { class: 'gauge-bar' }, [
        el('span', { style: 'width:' + (percent === null || percent === undefined ? 0 : Math.max(0, Math.min(100, percent))) + '%' })
      ]),
      el('p', { class: 'gauge-note', text: note })
    ]);
  }

  /**
   * The bytes, in the unit a reader would say them in.
   */
  function bytes(value) {
    if (value === null || value === undefined) return '—';
    var units = ['B', 'KB', 'MB', 'GB', 'TB', 'PB'];
    var index = 0;
    var number = Number(value);
    while (number >= 1024 && index < units.length - 1) {
      number = number / 1024;
      index += 1;
    }
    return (index === 0 ? number : number.toFixed(number < 10 ? 1 : 0)) + ' ' + units[index];
  }

  /**
   * The health of the machine, in two wings.
   *
   * **Each thing as a share of its own ceiling** ⇒ ⇒ ⇒ (the disk used of the
   * disk ⇒ ⇒ ⇒, the memory of the budget the process may use ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ —
   * and the two that are counts ⇒ ⇒ ⇒ (the queue, the load in cores ⇒ ⇒ ⇒)
   * have their own axes ⇒ ⇒ ⇒.
   *
   * @param {HTMLElement} host
   * @param {Array} samples
   */
  function drawHealthChart(host, samples) {
    // **The cores the machine has** ⇒ ⇒ ⇒ (the status the page already
    // fetched knows them ⇒ ⇒ ⇒ — the load is a number of cores ⇒ ⇒ ⇒).
    var status = state.status || {};
    var cores = (status.load && status.load.cores) || 1;
    var memory = status.memory || {};
    var budget = memory.budget === true;
    var limit = Number(memory.limit) || 0;
    var thresholds = status.thresholds || { diskPercent: 30, memoryPercent: 80 };
    var diskTotal = Number((status.disk || {}).total) || 0;

    var series = samples.map(function (sample) {
      return {
        bucket: sample.bucket,
        queued: Number(sample.queued) || 0,
        load: Number(sample.load) || 0,
        // **The real values** ⇒ ⇒ ⇒ (the disk's used bytes and the process's
        // memory ⇒ ⇒ ⇒ — not shares of them ⇒ ⇒ ⇒; a percentage of a disk
        // the reader cannot see the size of says nothing ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
        disk: sample.diskTotal ? (sample.diskTotal - (sample.diskFree || 0)) : 0,
        memory: Number(sample.rss) || 0
      };
    });

    // **Two wings** ⇒ ⇒ ⇒ — the upper one is about the work ⇒ ⇒ ⇒ (the queue
    // on the left axis ⇒ ⇒ ⇒, the load on the right ⇒ ⇒ ⇒) ⇒ ⇒ ⇒; **the
    // lower one is about the machine** ⇒ ⇒ ⇒ (the disk on the left ⇒ ⇒ ⇒,
    // the memory on the right ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    //
    // **Two units cannot share an axis** ⇒ ⇒ ⇒ (the queue is a count and the
    // load is a number of cores ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — so each wing has two axes
    // ⇒ ⇒ ⇒, and each axis writes its own unit ⇒ ⇒ ⇒.
    drawWing(host, {
      title: t('health.wingWork'),
      left: {
        label: t('health.axisQueue'),
        color: 'var(--purple)',
        values: series.map(function (point) { return point.queued; }),
        max: null,
        unit: ''
      },
      right: {
        label: t('health.axisLoad'),
        color: 'var(--blue)',
        values: series.map(function (point) { return point.load; }),
        // **The load can be more than the cores** ⇒ ⇒ (more tasks are waiting
        // than the machine can run ⇒ ⇒) ⇒ ⇒ — so the axis goes that far ⇒ ⇒.
        max: Math.max(cores, niceScale(series.map(function (point) { return point.load; }), true).max),
        format: function (value) { return num(value) + t('health.cores'); }
      },
      series: series,
      say: function (point) {
        return num(point.queued) + ' ' + t('health.axisQueue') +
          ', ' + num(point.load) + t('health.cores');
      }
    });

    // **The line where the instance warns** ⇒ ⇒ (the reader does not have to
    // know the threshold to see that the curve is over it ⇒ ⇒) ⇒ ⇒ — and it
    // is in the same unit as the curve ⇒ ⇒ (a line at "70%" next to a curve
    // in bytes says nothing ⇒ ⇒) ⇒ ⇒.
    var diskLine = diskTotal ? diskTotal * (1 - thresholds.diskPercent / 100) : null;
    var memoryLine = budget && limit ? limit * (thresholds.memoryPercent / 100) : null;

    drawWing(host, {
      title: t('health.wingMachine'),
      left: {
        label: t('health.axisDisk'),
        color: 'var(--pos)',
        values: series.map(function (point) { return point.disk; }),
        max: null,
        format: bytes,
        threshold: diskLine
      },
      right: {
        label: t('health.axisMemory'),
        color: 'var(--accent)',
        values: series.map(function (point) { return point.memory; }),
        // **The line is on the chart** ⇒ ⇒ (so the axis reaches it ⇒ ⇒ —
        // and the memory's line is only there when there is a budget ⇒ ⇒,
        // because against the memory of a whole machine it can never be
        // crossed ⇒ ⇒) ⇒ ⇒.
        max: memoryLine
          ? Math.max(memoryLine, niceScale(series.map(function (point) { return point.memory; }), true).max)
          : null,
        format: bytes,
        threshold: memoryLine
      },
      series: series,
      moments: true,
      say: function (point) {
        return bytes(point.disk) + ' ' + t('health.axisDisk') +
          ', ' + bytes(point.memory) + ' ' + t('health.axisMemory');
      }
    });
  }

  /**
   * One wing — **two axes, two curves, two units.**
   *
   * @param {HTMLElement} host
   * @param {object} wing  the two axes and the series they carry
   */
  function drawWing(host, wing) {
    var width = 1000;
    var height = 210;
    var pad = { top: 30, right: 58, bottom: 20, left: 58 };
    var plotW = width - pad.left - pad.right;
    var plotH = height - pad.top - pad.bottom;
    var count = wing.series.length;

    var svg = document.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('viewBox', '0 0 ' + width + ' ' + height);
    svg.setAttribute('class', 'chart health-chart');
    svg.setAttribute('role', 'img');
    svg.setAttribute('aria-label', wing.title);

    // **The top of each axis** ⇒ ⇒ (the biggest number on it ⇒ ⇒) — the left
    // axis counts, the right axis is a share ⇒ ⇒.
    var leftMax = wing.left.max !== null && wing.left.max !== undefined
      ? wing.left.max
      : niceScale(wing.left.values, true).max;
    var rightMax = wing.right.max !== null && wing.right.max !== undefined
      ? wing.right.max
      : niceScale(wing.right.values, true).max;

    function yAt(value, max) {
      return pad.top + plotH - (Math.max(0, Math.min(value, max)) / max) * plotH;
    }

    function xAt(index) {
      if (count <= 1) return pad.left + plotW / 2;
      return pad.left + (index / (count - 1)) * plotW;
    }

    // --- the grid ---
    [0, 0.5, 1].forEach(function (share) {
      var y = pad.top + plotH - share * plotH;
      var rule = document.createElementNS(SVG_NS, 'line');
      rule.setAttribute('x1', String(pad.left));
      rule.setAttribute('x2', String(width - pad.right));
      rule.setAttribute('y1', String(y));
      rule.setAttribute('y2', String(y));
      rule.setAttribute('class', 'chart-grid');
      svg.appendChild(rule);
    });

    // --- the two axes, each with its own unit ---
    [
      { side: wing.left, max: leftMax, x: pad.left - 8, anchor: 'end' },
      { side: wing.right, max: rightMax, x: width - pad.right + 8, anchor: 'start' }
    ].forEach(function (axis) {
      // **The axis tells the truth about its own scale** ⇒ ⇒ (rounding the
      // middle into the top made it say "0, 1, 1" ⇒ ⇒ — which is a scale
      // that lies about itself ⇒ ⇒) ⇒ ⇒.
      axisTicks(axis.max).forEach(function (value) {
        var share = axis.max ? value / axis.max : 0;
        var text = document.createElementNS(SVG_NS, 'text');
        text.setAttribute('x', String(axis.x));
        text.setAttribute('y', String(pad.top + plotH - share * plotH + 4));
        text.setAttribute('class', 'chart-axis');
        text.setAttribute('text-anchor', axis.anchor);
        // **Each axis writes its own unit** ⇒ ⇒ (a count, a number of cores
        // and a size are three different things ⇒ ⇒ — and the axis has to
        // say which is which ⇒ ⇒) ⇒ ⇒.
        text.textContent = axis.side.format
          ? axis.side.format(value)
          : axisNumber(value) + axis.side.unit;
        svg.appendChild(text);
      });
    });

    // --- the line where it warns ---
    [
      { side: wing.left, max: leftMax },
      { side: wing.right, max: rightMax }
    ].forEach(function (axis) {
      if (axis.side.threshold === null || axis.side.threshold === undefined) return;
      var y = yAt(axis.side.threshold, axis.max);
      if (y < pad.top || y > pad.top + plotH) return;
      var rule = document.createElementNS(SVG_NS, 'line');
      rule.setAttribute('x1', String(pad.left));
      rule.setAttribute('x2', String(width - pad.right));
      rule.setAttribute('y1', String(y));
      rule.setAttribute('y2', String(y));
      rule.setAttribute('class', 'chart-threshold');
      svg.appendChild(rule);
    });

    // --- the two curves ---
    [
      { side: wing.left, max: leftMax },
      { side: wing.right, max: rightMax }
    ].forEach(function (curve) {
      if (!count) return;
      var points = curve.side.values.map(function (value, index) {
        return xAt(index).toFixed(1) + ',' + yAt(value, curve.max).toFixed(1);
      });
      var path = document.createElementNS(SVG_NS, 'path');
      path.setAttribute('d', 'M' + points.join(' L'));
      path.setAttribute('class', 'chart-line');
      path.setAttribute('style', 'stroke: ' + curve.side.color);
      svg.appendChild(path);
    });

    // --- the name of the wing, and the first and the last moment ---
    var heading = document.createElementNS(SVG_NS, 'text');
    heading.setAttribute('x', String(pad.left));
    heading.setAttribute('y', String(16));
    // **The name of the wing is a title** ⇒ ⇒ ⇒ (it was written like an
    // axis label ⇒ ⇒ ⇒ — so it read as one more number on the axis ⇒ ⇒ ⇒).
    heading.setAttribute('class', 'chart-heading');
    heading.textContent = wing.title;
    svg.appendChild(heading);

    // **The moments are written once** ⇒ ⇒ (on the lower wing ⇒ ⇒ — the two
    // wings share one time ⇒ ⇒) ⇒ ⇒.
    if (count && wing.moments) {
      [0, count - 1].forEach(function (index, position) {
        var point = wing.series[index];
        var text = document.createElementNS(SVG_NS, 'text');
        text.setAttribute('x', String(position === 0 ? pad.left : width - pad.right));
        text.setAttribute('y', String(height - 6));
        text.setAttribute('class', 'chart-axis');
        text.setAttribute('text-anchor', position === 0 ? 'start' : 'end');
        text.textContent = momentLabel(point.bucket);
        svg.appendChild(text);
      });
    }

    host.appendChild(svg);

    // --- the hover: the crosshair, the two points, and the tip ---
    //
    // **The reader can read a number off the chart** ⇒ ⇒ (the values were
    // written for this ⇒ ⇒ — and nobody called them ⇒ ⇒) ⇒ ⇒.
    var tip = el('div', { class: 'chart-tip' });
    host.appendChild(tip);

    var cross = document.createElementNS(SVG_NS, 'line');
    cross.setAttribute('class', 'chart-cross');
    cross.setAttribute('y1', String(pad.top));
    cross.setAttribute('y2', String(pad.top + plotH));
    cross.style.opacity = '0';
    svg.appendChild(cross);

    var marks = [
      { side: wing.left, max: leftMax, color: wing.left.color },
      { side: wing.right, max: rightMax, color: wing.right.color }
    ].map(function (mark) {
      var dot = document.createElementNS(SVG_NS, 'circle');
      dot.setAttribute('class', 'chart-mark');
      dot.setAttribute('r', '4');
      dot.setAttribute('opacity', '0');
      dot.setAttribute('style', 'stroke: ' + mark.color);
      svg.appendChild(dot);
      return dot;
    });

    var hide = function () {
      cross.style.opacity = '0';
      marks.forEach(function (dot) { dot.setAttribute('opacity', '0'); });
      tip.classList.remove('is-on');
    };

    /** The bucket under the pointer. */
    var indexAt = function (x) {
      if (count <= 1) return 0;
      var index = Math.round(((x - pad.left) / plotW) * (count - 1));
      if (index < 0) index = 0;
      if (index > count - 1) index = count - 1;
      return index;
    };

    var show = function (event) {
      if (!count) return;
      var box = svg.getBoundingClientRect();
      var hostBox = host.getBoundingClientRect();
      // **The picture is scaled to the box** ⇒ ⇒ (the viewBox is a thousand
      // wide ⇒ ⇒ — and the box is not ⇒ ⇒) ⇒ ⇒.
      var scale = box.width ? width / box.width : 1;
      var index = indexAt((event.clientX - box.left) * scale);
      var point = wing.series[index];
      var px = xAt(index);

      cross.setAttribute('x1', String(px));
      cross.setAttribute('x2', String(px));
      cross.style.opacity = '1';

      marks.forEach(function (dot, side) {
        var axis = side === 0 ? wing.left : wing.right;
        var max = side === 0 ? leftMax : rightMax;
        dot.setAttribute('cx', String(px));
        dot.setAttribute('cy', String(yAt(axis.values[index], max)));
        dot.setAttribute('opacity', '1');
      });

      clear(tip);
      tip.appendChild(el('p', { class: 'chart-tip-when', text: momentLabel(point.bucket) }));
      tip.appendChild(el('p', { class: 'chart-tip-value', text: wing.say(point) }));
      tip.classList.add('is-on');

      // The tip sits beside the point, and inside the chart.
      var left = box.left - hostBox.left + px / scale + 16;
      if (left + tip.offsetWidth > hostBox.width) left = box.left - hostBox.left + px / scale - tip.offsetWidth - 16;
      tip.style.left = Math.max(4, left) + 'px';
      tip.style.top = '8px';
    };

    svg.addEventListener('mousemove', show);
    svg.addEventListener('mouseleave', hide);
  }

  /**
   * The numbers on an axis — **the bottom, the middle, and the top.**
   *
   * **The middle is a number of its own** ⇒ ⇒ (a scale that says "0, 1, 1"
   * lies about itself ⇒ ⇒) ⇒ ⇒.
   *
   * @param {number} max
   * @returns {Array}  the values, from the bottom to the top
   */
  function axisTicks(max) {
    if (!(max > 0)) return [0];
    var mid = max <= 4 ? Math.floor(max / 2) : max / 2;
    var out = [];
    [0, mid, max].forEach(function (value) {
      for (var i = 0; i < out.length; i++) {
        if (axisNumber(out[i]) === axisNumber(value)) return;
      }
      out.push(value);
    });
    return out;
  }

  /** A number on an axis, the way an axis writes it. */
  function axisNumber(value) {
    var rounded = Math.round(Number(value) * 10) / 10;
    return Number.isInteger(rounded) ? String(rounded) : String(rounded);
  }

  /** A bucket, as the reader reads it. */
  function momentLabel(bucket) {
    var at = Date.parse(String(bucket || ''));
    if (isNaN(at)) return String(bucket || '');
    return new Date(at).toLocaleString('en-US', {
      month: 'short', day: 'numeric', hour: '2-digit', minute: '2-digit'
    });
  }

  /**
   * The samples, as a curve: **the machine, over the window the reader
   * chose.**
   */
  function drawSamples() {
    var host = document.getElementById('sumimi-status-chart');
    if (!host) return;
    var range = healthRange();

    trace('load the samples of ' + range.minutes + ' minutes');
    request('/api/status/samples?minutes=' + range.minutes)
      .then(function (answer) {
        var samples = (answer && answer.samples) || [];
        clear(host);
        // **The samples are kept** ⇒ ⇒ (the verdict is made of them ⇒ ⇒ —
        // and the refresh must not lose the answer it already had ⇒ ⇒) ⇒ ⇒.
        state.statusSamples = samples;
        if (!samples.length) {
          host.appendChild(el('p', { class: 'empty-hint', text: t('health.noSamples') }));
          paintVerdict(healthVerdict(samples));
          return;
        }
        drawHealthChart(host, samples);
        paintVerdict(healthVerdict(samples));
        paintSpan(samples);
      })
      .catch(function () {
        clear(host);
        host.appendChild(el('p', { class: 'empty-hint', text: t('health.noSamplesRead') }));
      });
  }

  // --- the site view -------------------------------------------------------

  /**
   * Open the site view over the wall.
   * @param {string} id  the website id
   */
  function openSite(id) {
    trace('open the site ' + id);
    // The wall keeps its own window; the site brings its own.
    saveView(state.wallView);
    state.openSiteId = id;
    state.view = 'site';
    useView(viewOf(id));
    writeHashState();
    syncSide();
    syncTitle();
    renderSite();
    loadSite();
    scheduleRefresh();
  }

  /** Back to the wall. */
  function closeSite() {
    trace('back to the wall');
    if (state.openSiteId) saveView(viewOf(state.openSiteId));
    state.openSiteId = null;
    state.site = null;
    state.view = 'wall';
    useView(state.wallView);
    writeHashState();
    syncSide();
    syncTitle();
    renderWall();
    scheduleRefresh();
  }

  /**
   * The log of the sessions or of the events — **a page of its own.**
   *
   * The reference keeps them on pages of their own ⇒ ⇒ ⇒ — and that is not
   * only tidiness ⇒ ⇒ ⇒: the site's page then carries no log at all ⇒ ⇒ ⇒,
   * and the log is fetched only by the reader who went looking for it ⇒ ⇒ ⇒.
   *
   * @param {string} kind  'sessions' or 'events'
   * @param {string} [id]  the website; the one on screen by default
   */
  function openLog(kind, id) {
    var websiteId = id || state.openSiteId;
    if (!websiteId) return;
    trace('open the ' + kind + ' log');
    saveView(state.wallView);
    state.openSiteId = websiteId;
    state.view = kind;
    useView(viewOf(websiteId));
    writeHashState();
    syncSide();
    syncTitle();
    renderLog(kind);
    loadLog(kind);
    scheduleRefresh();
  }

  /** Back to the site the log belongs to. */
  function closeLog() {
    var id = state.openSiteId;
    if (id) saveView(viewOf(id));
    state.view = 'site';
    writeHashState();
    syncTitle();
    renderSite();
    loadSite();
    scheduleRefresh();
  }

  /** Draw the log — **the page is the log.** */
  function renderLog(kind) {
    if (!wallRoot) return;
    var website = findWebsite(state.openSiteId);
    if (!website) return;

    clear(wallRoot);
    wallRoot.className = 'wall is-site';

    var head = el('div', { class: 'page-head' });
    var body = el('div', { class: 'page-body' });
    wallRoot.appendChild(head);
    wallRoot.appendChild(body);

    head.appendChild(el('div', { class: 'page-title' }, [
      el('span', { class: 'screen-favicon' }, [siteMark(website)]),
      el('h2', { text: website.name || website.domain || website.id }),
      el('button', {
        type: 'button',
        class: 'btn btn-sm',
        title: t('site.backToSite'),
        onclick: function () { closeLog(); }
      }, ['← ' + t('site.backToSite')])
    ]));

    body.appendChild(kind === 'sessions' ? sessionsCard([]) : eventsCard([]));
  }

  /** Load the log — **the one thing this page wants.** */
  function loadLog(kind) {
    var website = findWebsite(state.openSiteId);
    if (!website || !wallRoot) return;

    startLoading();
    lastLoad = { count: 0, server: 0, total: 0 };
    var started = Date.now();
    var id = encodeURIComponent(website.id);
    var query = statsQuery(rangeWindow());

    request('/api/websites/' + id + '/' + kind + query + '&limit=' + LOG_LIMIT)
      .then(function (rows) {
        stopLoading();
        lastLoad.total = Date.now() - started;

        clear(wallRoot);
        wallRoot.className = 'wall is-site';
        var body = el('div', { class: 'page-body' });
        wallRoot.appendChild(body);
        // **The head is the top bar** ⇒ ⇒ (one row, not two ⇒ ⇒) ⇒ ⇒.
        setHeader({
          lead: el('span', { class: 'screen-favicon' }, [siteMark(website)]),
          tools: el('button', {
            type: 'button',
            class: 'btn btn-sm',
            title: t('site.backToSite'),
            onclick: function () { closeLog(); }
          }, ['← ' + t('site.backToSite')])
        });
        body.appendChild(kind === 'sessions' ? sessionsCard(rows || []) : eventsCard(rows || []));
        showTiming();
      })
      .catch(function (error) {
        stopLoading();
        if (error instanceof ApiError && error.status === 401) {
          handleUnauthorized();
          return;
        }
        if (!wallRoot) return;
        clear(wallRoot);
        wallRoot.className = 'wall is-site';
        wallRoot.appendChild(el('div', { class: 'empty' }, [
          el('p', { class: 'empty-title', text: t('site.cannotLoad') }),
          el('p', { class: 'empty-hint', text: errorMessage(error) })
        ]));
      });
  }

  /** Load everything the site view shows. */
  function loadSite() {
    trace('load the site');
    var website = findWebsite(state.openSiteId);
    if (!wallRoot) return;

    // **The website is gone** ⇒ ⇒ ⇒ (the page says so ⇒ ⇒ ⇒ instead of
    // keeping its last numbers on the screen ⇒ ⇒ ⇒).
    if (!website) {
      state.site = null;
      state.openSiteId = null;
      state.view = 'wall';
      useView(state.wallView);
      writeHashState();
      syncTitle();
      renderWall();
      return;
    }

    var id = encodeURIComponent(website.id);
    var period = rangeWindow();
    var query = statsQuery(period);

    startLoading();
    lastLoad = { count: 0, server: 0, total: 0 };
    var started = Date.now();

    var requests = [
      request('/api/websites/' + id + '/stats' + query),
      request('/api/websites/' + id + '/stats/timeseries' + query),
      request('/api/websites/' + id + '/stats/pages' + query + '&limit=' + BREAKDOWN_LIMIT),
      request('/api/websites/' + id + '/stats/referrers' + query + '&limit=' + BREAKDOWN_LIMIT),
      request('/api/websites/' + id + '/stats/browsers' + query + '&limit=' + BREAKDOWN_LIMIT),
      request('/api/websites/' + id + '/stats/os' + query + '&limit=' + BREAKDOWN_LIMIT),
      request('/api/websites/' + id + '/stats/devices' + query + '&limit=' + BREAKDOWN_LIMIT),
      request('/api/websites/' + id + '/stats/regions' + query + '&limit=' + BREAKDOWN_LIMIT),
      request('/api/websites/' + id + '/stats/languages' + query + '&limit=' + BREAKDOWN_LIMIT),
      request('/api/websites/' + id + '/stats/screens' + query + '&limit=' + BREAKDOWN_LIMIT),
      request('/api/websites/' + id + '/stats/events' + query + '&limit=' + BREAKDOWN_LIMIT)
      // **The logs are not here** ⇒ ⇒ — they have pages of their own ⇒ ⇒
      // (the way the reference has them ⇒ ⇒), so the site page carries no
      // log at all ⇒ ⇒.
    ];

    // **The chart's two series** ⇒ ⇒ (the visits and the visitors ⇒ ⇒ — the
    // bar is one of them on top of the other ⇒ ⇒) ⇒ ⇒.
    requests.push(request('/api/websites/' + id + '/stats/timeseries' + query + '&metric=views'));
    requests.push(request('/api/websites/' + id + '/stats/timeseries' + query + '&metric=visitors'));

    // **The countries' own aggregate** ⇒ ⇒ — the map's hover wants the
    // country's numbers, not the breakdown's one number ⇒ ⇒.
    requests.push(request('/api/websites/' + id + '/stats/regions/metrics' + query));

    // The previous period, for the dashed line — when there is one.
    var previous = hasComparison() ? previousWindow() : null;
    if (previous) {
      requests.push(request('/api/websites/' + id + '/stats/timeseries' + statsQuery(previous) + '&metric=views'));
    }

    Promise.all(requests)
      .then(function (results) {
        stopLoading();
        lastLoad.total = Date.now() - started;

        // **The two series, one strip** ⇒ ⇒ (the visits and the visitors
        // ⇒ ⇒ — the bar is the visitors with the extra trips on top ⇒ ⇒) ⇒ ⇒.
        var visits = fillBuckets(results[11], period);
        var people = fillBuckets(results[12], period);

        var data = {
          stats: results[0],
          // **The gaps are filled here** ⇒ ⇒ ⇒ (the server sends the buckets
          // that have rows ⇒ ⇒ ⇒ and the bars have to make one strip ⇒ ⇒ ⇒).
          series: visits.map(function (point, index) {
            return {
              name: point.name,
              date: point.date,
              value: point.value,
              visitors: people[index] ? people[index].value : 0
            };
          }),
          pages: results[2],
          referrers: results[3],
          browsers: results[4],
          os: results[5],
          devices: results[6],
          regions: results[7],
          // **The countries' aggregate** ⇒ ⇒ — the map's hover ⇒ ⇒.
          countryMetrics: results[13],
          languages: results[8],
          screens: results[9],
          events: results[10],
          sessions: [],
          eventLog: [],
          previous: previous ? fillBuckets(results[14], previous) : null
        };

        state.site = { website: website, data: data };
        renderSite();
        showTiming();
      })
      .catch(function (error) {
        stopLoading();
        if (error instanceof ApiError && error.status === 401) {
          handleUnauthorized();
          return;
        }
        if (!wallRoot) return;
        clear(wallRoot);
        wallRoot.className = 'wall is-site';
        wallRoot.appendChild(el('div', { class: 'empty' }, [
          el('p', { class: 'empty-title', text: t('site.cannotLoad') }),
          el('p', { class: 'empty-hint', text: errorMessage(error) }),
          el('button', {
            type: 'button',
            class: 'btn',
            onclick: function () { loadSite(); }
          }, [t('wall.tryAgain')])
        ]));
      });
  }

  /**
   * The window of the uptime question — **the window the reader is looking
   * at.**
   *
   * "Everything" has no window for the traffic ⇒ ⇒ ⇒, but the uptime has
   * one: the checks that are there ⇒ ⇒ ⇒.
   */

  /**
   * A duration in milliseconds — **the way a reader would say it.**
   *
   * @param {number} ms
   * @returns {string}
   */
  function latency(ms) {
    if (ms === null || ms === undefined) return '—';
    var value = Number(ms);
    if (!isFinite(value)) return '—';
    if (value < 1000) return Math.round(value) + ' ms';
    if (value < 60000) return (value / 1000).toFixed(value < 10000 ? 1 : 0) + ' s';
    return Math.round(value / 60000) + ' min';
  }

  /** The moment of a check — the server writes it without a zone. */

  /**
   * The checks, cut into the buckets of the window — **the bar.**
   *
   * **One bar per bucket** ⇒ ⇒ ⇒ (the bucket is the unit the reader thinks
   * in ⇒ ⇒ ⇒ — the same unit the chart's strip uses ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — **and
   * the worst of the bucket is the bucket's news** ⇒ ⇒ ⇒ (a bucket in which
   * the site was down once was a bucket in which it was down ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   * **A bucket in which nothing could be said is not a bucket in which the
   * site was down** ⇒ ⇒ ⇒ (we were offline ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   *
   * @param {Array} checks
   * @param {object} window  `{ start, end }` in milliseconds
   * @returns {Array}  the buckets, oldest first
   */

  /**
   * Render the site view inside the modal.
   */
  function renderSite() {
    if (!wallRoot || !state.site) return;

    var website = state.site.website;
    var data = state.site.data;
    var view = viewOf(website.id);

    // **The site view is a page of its own** ⇒ ⇒ ⇒ (its own address ⇒ ⇒ ⇒
    // and nothing floats over the wall ⇒ ⇒ ⇒).
    clear(wallRoot);
    wallRoot.className = 'wall is-site';

    var body = el('div', { class: 'page-body' });
    wallRoot.appendChild(body);

    // --- the head ---
    // **The head is the top bar** ⇒ ⇒ (there is one row, not two ⇒ ⇒) ⇒ ⇒ —
    // the site's mark sits beside the title ⇒ ⇒ and the tools go to the right
    // ⇒ ⇒ (the name the bar already carries is the site's name ⇒ ⇒ — saying
    // it twice was a row of nothing ⇒ ⇒) ⇒ ⇒.
    var siteMarkBox = el('span', { class: 'screen-favicon' }, [siteMark(website)]);

    var exportButton = el('button', {
      type: 'button',
      class: 'btn btn-sm',
      title: t('site.export'),
      onclick: function () {
        exportCsv(website, data);
      }
    }, [icon('csv', 'icon-sm'), el('span', { text: t('shell.csv') })]);

    // **The logs are in the menu** ⇒ ⇒ — they have pages of their own ⇒ ⇒.
    var sessionsButton = el('button', {
      type: 'button',
      class: 'btn btn-sm',
      title: t('site.sessions'),
      onclick: function () { openLog('sessions'); }
    }, [icon('sessions', 'icon-sm'), el('span', { text: t('site.sessions') })]);

    var eventLogButton = el('button', {
      type: 'button',
      class: 'btn btn-sm',
      title: t('site.eventLog'),
      onclick: function () { openLog('events'); }
    }, [icon('eventLog', 'icon-sm'), el('span', { text: t('site.eventLog') })]);

    var wideButton = el('button', {
      type: 'button',
      class: 'btn btn-sm',
      title: t('site.wider'),
      'aria-label': t('site.wider'),
      onclick: function () {
        // **The whole screen** ⇒ ⇒ ⇒ (what the button says it does ✓ ⇒ ⇒).
        if (document.fullscreenElement) {
          if (document.exitFullscreen) document.exitFullscreen();
        } else if (document.documentElement.requestFullscreen) {
          document.documentElement.requestFullscreen();
        } else if (wallRoot) {
          wallRoot.classList.toggle('is-wide');
        }
      }
    }, [el('span', { class: 'icon icon-sm', text: '⤢' }), el('span', { text: t('site.wider') })]);

    var closeButton = el('button', {
      type: 'button',
      class: 'btn btn-icon',
      title: t('shell.wall'),
      'aria-label': t('shell.wall'),
      onclick: function () {
        closeSite();
      }
    }, ['\u2190']);

    var timing = el('span', {
      class: 'timing',
      id: 'sumimi-site-timing',
      title: t('site.timing'),
      text: '—'
    });

    var tvButton = el('button', {
      type: 'button',
      class: 'btn btn-sm',
      title: t('wall.tvTitle'),
      onclick: function () {
        closeSite();
        openTv(website.id);
      }
    }, [icon('tv', 'icon-sm'), el('span', { text: t('wall.tv') })]);

    // **Every item of the menu has a name** ⇒ ⇒ — two of them had only an
    // icon ⇒ ⇒, and an item with no name is an item nobody can say out
    // loud ⇒ ⇒.
    // **The site's own settings are on the bar** ⇒ ⇒ ⇒ (they were two clicks
    // away, in a menu at the end of it ⇒ ⇒ ⇒ — and "settings" meant two
    // things: this one and the instance's ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    var configButton = el('button', {
      type: 'button',
      class: 'btn btn-icon',
      title: t('tv.config'),
      'aria-label': t('tv.config'),
      onclick: function () {
        openConfig(website.id);
      }
    }, [icon('settings', 'icon-sm')]);

    // **The rest is behind one button** ⇒ ⇒ ⇒ (six controls in a row is a
    // row of buttons ⇒ ⇒ ⇒ — and on a phone it wraps over three lines ⇒ ⇒
    // ⇒ and says nothing about which of them matter ⇒ ⇒ ⇒).
    var moreMenu = el('details', { class: 'more-menu' }, [
      el('summary', { class: 'btn btn-icon', title: t('site.more'), 'aria-label': t('site.more') }, ['\u22ef']),
      el('div', { class: 'more-menu-box' }, [
        exportButton,
        tvButton,
        sessionsButton,
        eventLogButton,
        wideButton
      ])
    ]);

    setHeader({
      lead: siteMarkBox,
      // **The website's settings stand by its name** ⇒ ⇒ ⇒ (the button was at
      // the far end of the bar ⇒ ⇒ ⇒ — a long way from the thing it belongs
      // to ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
      actions: configButton,
      tools: el('div', { class: 'page-tools' }, [
        rangePicker(),
        timing,
        moreMenu,
        closeButton
      ])
    });

    // --- the body ---
    var inner = el('div', { class: 'page-body-inner' });
    body.appendChild(inner);

    // The filters that are in force.
    var filterBar = el('div', { class: 'filter-bar' });
    FILTER_DEFS.forEach(function (def) {
      var value = state.filters[def.key];
      if (!value) return;
      filterBar.appendChild(el('span', { class: 'chip' }, [
        el('span', { class: 'chip-kind', text: def.label + ':' }),
        el('span', { class: 'chip-value', title: value, text: value }),
        el('button', {
          type: 'button',
          class: 'chip-x',
          title: t('site.removeFilter'),
          'aria-label': t('site.removeFilterOf') + def.label + ' filter',
          onclick: function () {
            delete state.filters[def.key];
            writeHashState();
            loadSite();
          }
        }, ['×'])
      ]));
    });

    var filterCount = FILTER_DEFS.filter(function (def) {
      return state.filters[def.key];
    }).length;

    if (filterCount) {
      filterBar.appendChild(el('button', {
        type: 'button',
        class: 'filter-clear',
        onclick: function () {
          state.filters = {};
          writeHashState();
          loadSite();
        }
      }, [t('site.clearAll')]));
    }

    inner.appendChild(filterBar);

    // **The window and what it is compared with, said once** ⇒ ⇒ ⇒ (it used
    // to be under every tile ⇒ ⇒ ⇒ — five copies of the same sentence ⇒ ⇒ ⇒,
    // and on a phone they were cut off half way ⇒ ⇒ ⇒).
    var basis = state.range === 'all'
      ? t('compare.basisAll')
      : tp('compare.basis', rangeLength(state.range));
    inner.appendChild(el('p', { class: 'wall-sub', text: rangeLabel() + ' · ' + basis }));

    // The five metrics.
    inner.appendChild(el('section', { class: 'tiles', 'aria-label': t('site.metrics') }, [
      metricTile(t('metric.pageviews'), data.stats && data.stats.pageviews, 'pageviews'),
      metricTile(t('metric.visitors'), data.stats && data.stats.visitors, 'visitors'),
      metricTile(t('metric.views'), data.stats && data.stats.views, 'views'),
      metricTile(t('metric.bounces'), data.stats && data.stats.bounces, 'bounces'),
      metricTile(t('metric.duration'), data.stats && data.stats.visitDuration, 'duration')
    ]));

    // The traffic chart.
    // **The shape of the chart is the reader's** ⇒ ⇒ ⇒ (the bars are the
    // default ⇒ ⇒ ⇒ — a bucket is the unit a reader thinks in ⇒ ⇒ ⇒ — and
    // the line is still one click away ⇒ ⇒ ⇒).
    var shapeButton = el('button', {
      type: 'button',
      class: 'btn btn-sm',
      title: view.bars ? t('site.chartLine') : t('site.chartBars'),
      'aria-pressed': view.bars ? 'true' : 'false',
      onclick: function () {
        view.bars = !view.bars;
        saveView(view);
        loadSite();
      }
    }, [view.bars ? t('site.chartBars') : t('site.chartLine')]);

    var chartCard = el('section', { class: 'card card-wide' }, [
      el('h2', { class: 'card-title' }, [
        icon('pageviews', 'card-icon'),
        el('span', { text: t('site.overTimeStacked') }),
        el('span', { class: 'card-note', text: rangeLabel() }),
        shapeButton
      ]),
      el('div', { class: 'chart-wrap', id: 'sumimi-chart' })
    ]);
    inner.appendChild(chartCard);

    // **The map** ⇒ ⇒ ⇒ (where the visitors are is a question the numbers
    // alone cannot answer ⇒ ⇒ ⇒).
    inner.appendChild(mapCard(data.regions || [], data.countryMetrics || []));

    if (hasComparison() && data.previous) {
      chartCard.appendChild(el('div', { class: 'chart-legend' }, [
        el('span', {}, [el('i'), el('span', { text: t('site.thisPeriod') })]),
        el('span', {}, [el('i', { class: 'is-previous' }), el('span', { text: t('site.previousPeriod') })])
      ]));
    }

    var chartHost = document.getElementById('sumimi-chart');
    if (chartHost) {
      chartHost._sumimiBars = view.bars !== false;
      drawChart(chartHost, data.series || [], data.previous || null);
    }

    // The breakdowns.
    //
    // **What each card counts** ⇒ ⇒ ⇒ — the pages and the sources count page
    // views ⇒ ⇒ ⇒ (the same rows the tile above counts ⇒ ⇒ ⇒); the rest
    // count visitors ⇒ ⇒ ⇒ (a person, once per group ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    var stats = data.stats || {};
    var pageviews = stats.pageviews && typeof stats.pageviews.value === 'number' ? stats.pageviews.value : 0;
    var visitors = stats.visitors && typeof stats.visitors.value === 'number' ? stats.visitors.value : 0;
    var byViews = { label: t('metric.pageviews'), total: pageviews };
    var byVisitors = { label: t('metric.visitors'), total: visitors };

    var grid = el('div', { class: 'grid' });
    grid.appendChild(breakdownCard(t('site.topPages'), data.pages, 'url', 'pages', null, byViews, 'pages'));
    grid.appendChild(breakdownCard(t('site.referrers'), data.referrers, 'referrer', 'sources', null, byViews, 'referrers'));
    grid.appendChild(breakdownCard(t('site.browsers'), data.browsers, 'browser', 'browsers', function (row) {
        return icon(BROWSER_ICONS[row.name] || 'browser-generic', 'row-icon');
      }, byVisitors, 'browsers'));
    grid.appendChild(breakdownCard(t('site.operatingSystems'), data.os, 'os', 'os', function (row) {
        return icon(osIcon(row.name), 'row-icon');
      }, byVisitors, 'os'));
    grid.appendChild(breakdownCard(t('site.devices'), data.devices, 'device', 'devices', function (row) {
        return el('span', { class: 'row-emoji', text: deviceOf(row.name) });
      }, byVisitors, 'devices'));
    grid.appendChild(breakdownCard(t('panel.regions'), data.regions, 'region', 'regions', function (row) {
        return el('span', { class: 'row-emoji', text: flagOf(row.name) });
      }, byVisitors, 'regions'));
    grid.appendChild(breakdownCard(t('site.languages'), data.languages, null, 'languages', function (row) {
        return el('span', { class: 'row-emoji', text: languageFlag(row.name) });
      }, byVisitors, 'languages'));
    grid.appendChild(breakdownCard(t('site.screens'), data.screens, null, 'screens', function (row) {
        return el('span', { class: 'row-emoji', text: deviceOf(screenClass(row.name)) });
      }, byVisitors, 'screens'));
    // **The custom events have no tile above them** ⇒ ⇒ ⇒ — so their card
    // says how many, and has no share to say ⇒ ⇒ ⇒.
    grid.appendChild(breakdownCard(t('site.customEvents'), data.events, null, 'events', null, {
      label: t('site.customEvents'),
      total: null
    }, 'events'));
    inner.appendChild(grid);


  }

  /** The label of the window in force. */
  function rangeLabel() {
    if (state.range === 'custom' && state.custom) {
      var from = new Date(state.custom.start).toLocaleDateString('en-US', { month: 'short', day: '2-digit' });
      var to = new Date(state.custom.end - 1).toLocaleDateString('en-US', { month: 'short', day: '2-digit' });
      return from + ' – ' + to;
    }
    // **A window that is not the present one says its dates** ⇒ ⇒ (the name
    // of the length would be a lie ⇒ ⇒).
    if (state.offset) {
      var window = rangeWindow();
      var first = new Date(window.start).toLocaleDateString('en-US', { month: 'short', day: '2-digit' });
      var last = new Date(window.end - 1).toLocaleDateString('en-US', { month: 'short', day: '2-digit' });
      return first + ' – ' + last;
    }
    return rangeName(state.range);
  }

  /** The icon of each number on the page. */
  var TILE_ICONS = {
    pageviews: 'pageviews',
    visitors: 'visitors',
    views: 'views',
    bounces: 'bounces',
    duration: 'duration'
  };

  /**
   * One metric tile.
   * @param {string} label
   * @param {object} metric  { value, change }
   * @param {string} kind    'pageviews' | 'visitors' | 'views' | 'bounces' | 'duration'
   * @returns {HTMLElement}
   */
  function metricTile(label, metric, kind) {
    // **Nothing is not zero** ⇒ ⇒ ⇒ (a site that has never been visited
    // shows a dash ⇒ ⇒ ⇒ and a site with no traffic in the window shows
    // zero ⇒ ⇒ ⇒ — two different things ✓ ⇒ ⇒ ⇒).
    var known = metric && typeof metric.value === 'number';
    var value = known ? metric.value : 0;
    // **There is no change when there is no period to compare with** ⇒ ⇒ ⇒.
    var hasChange = metric && typeof metric.change === 'number';
    var change = hasChange ? metric.change : 0;
    var shown = kind === 'duration' ? duration(value) : smartNum(value);

    var direction = change > 0 ? 'up' : change < 0 ? 'down' : 'flat';
    // For bounces a rise is not good news, so the colour is inverted.
    var positive = kind === 'bounces' ? change <= 0 : change >= 0;

    // **"Everything" has no period before it** ⇒ there is no change to show,
    // and the number the server sends for it is not one.
    var comparable = state.range !== 'all';

    // **A change of a thousand per cent is not a change** ⇒ ⇒ ⇒ (the same
    // rule as the wall ⇒ ⇒ ⇒).
    if (comparable && hasChange && Math.abs(change) > 999) {
      comparable = false;
      hasChange = false;
    }

    var delta = el('span', {
      class: 'tile-delta tile-delta-' + direction + (positive ? ' is-positive' : ' is-negative'),
      title: comparable && hasChange ? t('site.vsPrevious') : t('site.newTraffic'),
      text: comparable && known && hasChange ? (change > 0 ? '+' : '') + change.toFixed(1) + '%' : '—'
    });

    return el('article', { class: 'tile' }, [
      el('h3', { class: 'tile-label' }, [
        icon(TILE_ICONS[kind] || 'pageviews', 'tile-icon'),
        el('span', { text: label })
      ]),
      el('p', { class: 'tile-value', text: known ? shown : '—' }),
      el('p', { class: 'tile-change', title: comparable ? t('site.vsPrevious') : t('site.noEarlier') }, [delta])
    ]);
  }

  /**
   * The map: the world, with the countries the visitors came from.
   *
   * **A country you can click** ⇒ ⇒ ⇒ (the region filter is one click away
   * ⇒ ⇒ ⇒ — the map is not a picture, it is a filter with a picture on it
   * ⇒ ⇒ ⇒).
   *
   * @param {Array} rows  the region breakdown
   * @returns {HTMLElement}
   */
  function mapCard(rows, metrics) {
    var card = el('section', { class: 'card card-wide' }, [
      el('h2', { class: 'card-title' }, [
        icon('map', 'card-icon'),
        el('span', { text: t('site.map') }),
        el('span', { class: 'card-note', text: t('site.clickToFilter') })
      ]),
      el('div', { class: 'map-holder', text: t('site.mapLoading') })
    ]);

    loadMap().then(function (map) {
      var holder = card.querySelector('.map-holder');
      if (!holder || !map) return;
      clear(holder);
      holder.appendChild(drawMap(map, rows, metrics, holder));
    }).catch(function () {
      var holder = card.querySelector('.map-holder');
      if (holder) holder.textContent = t('site.mapMissing');
    });

    return card;
  }

  /**
   * Draw the map, with the countries the visitors came from in blue.
   * @param {object} map
   * @param {Array} rows
   * @returns {SVGElement}
   */
  function drawMap(map, rows, metrics, holder) {
    var values = {};
    (rows || []).forEach(function (row) {
      var code = String(row.name || '').toUpperCase();
      if (code.length === 2) values[code] = row.value;
    });

    // **The countries' own numbers** ⇒ ⇒ — the breakdown gives one number per
    // country (its visitors) ⇒ ⇒ and the hover wants the summary ⇒ ⇒.
    var totals = {};
    var allVisitors = 0;
    (metrics || []).forEach(function (row) {
      var code = String(row.name || '').toUpperCase();
      if (code.length !== 2) return;
      totals[code] = row;
      allVisitors += Number(row.visitors || 0);
    });

    var max = 0;
    Object.keys(values).forEach(function (code) {
      if (values[code] > max) max = values[code];
    });

    var svg = document.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('viewBox', map.viewBox || ('0 0 ' + map.width + ' ' + map.height));
    svg.setAttribute('class', 'map');
    svg.setAttribute('role', 'img');
    svg.setAttribute('aria-label', t('site.map'));

    Object.keys(map.countries).forEach(function (code) {
      var path = document.createElementNS(SVG_NS, 'path');
      path.setAttribute('d', map.countries[code]);
      path.setAttribute('class', 'map-country');
      path.setAttribute('data-code', code);

      var value = values[code] || 0;
      if (value && max) {
        // **Three steps of blue** ⇒ ⇒ ⇒ (a gradient would be prettier and
        // would say less ⇒ ⇒ ⇒ — how many there are is what matters).
        var level = Math.ceil((value / max) * 3);
        path.setAttribute('class', 'map-country has-visitors');
        path.setAttribute('data-level', String(level));
        path.setAttribute('data-value', String(value));
      }
      svg.appendChild(path);
    });

    // **A country you can click** ⇒ ⇒ ⇒.
    svg.addEventListener('click', function (event) {
      var target = event.target;
      if (!target || !target.getAttribute) return;
      var code = target.getAttribute('data-code');
      if (!code) return;
      toggleFilter('region', code);
    });

    // **The hover: the country's own summary** ⇒ ⇒ ⇒ — the number the map
    // colours by is one number ⇒ ⇒ ⇒ and the reader wants the rest of it
    // ⇒ ⇒ ⇒ ⇒ (the page views, the visits, and the share of the site's
    // visitors) ⇒ ⇒ ⇒.
    var tip = el('div', { class: 'map-tip' });
    if (holder) holder.appendChild(tip);

    var hide = function () {
      tip.classList.remove('is-on');
    };

    var show = function (event) {
      var target = event.target;
      if (!target || !target.getAttribute) return;
      var code = target.getAttribute('data-code');
      var row = code ? totals[code] : null;
      if (!row) {
        hide();
        return;
      }

      clear(tip);
      tip.appendChild(el('p', { class: 'map-tip-name', text: countryName(code) }));
      tip.appendChild(el('p', {
        class: 'map-tip-value',
        text: t('metric.pageviews') + ' ' + wholeNumber(row.pageviews) +
          ' · ' + t('metric.visitors') + ' ' + wholeNumber(row.visitors) +
          ' · ' + t('metric.views') + ' ' + wholeNumber(row.visits)
      }));
      if (allVisitors > 0) {
        tip.appendChild(el('p', {
          class: 'map-tip-share',
          text: shareText(row.visitors, allVisitors)
        }));
      }
      tip.classList.add('is-on');

      // **The tip sits beside the pointer** ⇒ ⇒ — inside the map's own box
      // ⇒ ⇒ (so it never leaves the card) ⇒ ⇒.
      if (!holder) return;
      var box = holder.getBoundingClientRect();
      var left = event.clientX - box.left + 14;
      if (left + tip.offsetWidth > box.width) {
        left = event.clientX - box.left - tip.offsetWidth - 14;
      }
      tip.style.left = Math.max(4, left) + 'px';
      tip.style.top = Math.max(4, event.clientY - box.top - 12) + 'px';
    };

    svg.addEventListener('mousemove', show);
    svg.addEventListener('mouseleave', hide);

    return svg;
  }

  /** **The name of a country, in the reader's language.** */
  function countryName(code) {
    try {
      var names = new Intl.DisplayNames([language], { type: 'region' });
      return names.of(code) || code;
    } catch (error) {
      return code;
    }
  }

  /** A whole number, with the separators the reader reads. */
  function wholeNumber(value) {
    var number = Number(value || 0);
    try {
      return number.toLocaleString(language);
    } catch (error) {
      return String(number);
    }
  }

  /** **The share of the site's visitors** — the country's own, in per cent. */
  function shareText(part, whole) {
    if (!whole) return '';
    var percent = (Number(part || 0) / whole) * 100;
    var text = percent >= 10 ? percent.toFixed(0) : percent.toFixed(1);
    return t('map.share') + ' ' + text + '%';
  }

  /**
   * The search the reader has typed — **one term per card.**
   *
   * **They live outside the render** ⇒ ⇒ (the panel redraws itself every
   * thirty seconds ⇒ ⇒ — a term typed into a card has to still be there
   * after the redraw ⇒ ⇒) ⇒ ⇒.
   */
  var searches = {};

  /** How many rows a search shows — more than the table, so a search that
   *  matches a lot is still readable. */
  var SEARCH_LIMIT = 50;

  /** How many rows a search of a log looks at — the logs are long. */
  var LOG_SEARCH_LIMIT = 1000;

  /**
   * Ask for the rows of a breakdown, and hand back the ones that match.
   *
   * **A thousand rows, not fifteen** ⇒ ⇒ ⇒ (the table shows fifteen ⇒ ⇒ ⇒ —
   * a search over fifteen rows is a search that cannot find anything ⇒ ⇒ ⇒)
   * ⇒ ⇒ ⇒, and **the counts are the same either way** ⇒ ⇒ ⇒ (the breakdown
   * counts each group over the whole window ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   *
   * @param {string} endpoint  the breakdown's name (`pages`, `referrers`, …)
   * @param {string} term
   * @param {function} onResult  called with the rows that match
   */
  function breakdownSearch(endpoint, term, onResult) {
    var id = encodeURIComponent(state.openSiteId);
    // **The search is the server's** ⇒ ⇒ ⇒ — it looks at every row of the
    // window ⇒ ⇒ ⇒ (the table shows fifteen ⇒ ⇒ ⇒; the search is not limited
    // to the fifteen ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    var query = statsQuery(rangeWindow()) + '&limit=' + SEARCH_LIMIT +
      '&search=' + encodeURIComponent(term);
    request('/api/websites/' + id + '/stats/' + endpoint + query).then(function (rows) {
      onResult(rows);
    }).catch(function (error) {
      noteFailure(errorMessage(error), endpoint);
    });
  }

  /**
   * The search box of a card.
   *
   * @param {string} title
   * @param {string} endpoint
   * @param {function} onResult
   * @returns {HTMLElement}
   */
  function searchBox(title, key, fetchRows, onResult) {
    var input = el('input', {
      type: 'search',
      class: 'card-search',
      placeholder: t('site.search'),
      'aria-label': title
    });
    input.value = searches[key] || '';
    var timer = null;
    input.addEventListener('input', function () {
      var value = input.value;
      if (timer) clearTimeout(timer);
      timer = setTimeout(function () {
        searches[key] = value;
        if (!value) {
          onResult(null);
          return;
        }
        fetchRows(value, onResult);
      }, 250);
    });
    return input;
  }

  /**
   * The rows of a log that match a term.
   *
   * **A log row is many things at once** ⇒ ⇒ (a session has a url, a browser,
   * a device, a referrer ⇒ ⇒) ⇒ ⇒ — so the term is looked for in the whole
   * row ⇒ ⇒.
   *
   * @param {Array} rows
   * @param {string} term
   * @returns {Array}
   */
  function searchLogRows(rows, term) {
    if (!term) return Array.isArray(rows) ? rows : [];
    var needle = term.toLowerCase();
    return (Array.isArray(rows) ? rows : []).filter(function (row) {
      return JSON.stringify(row).toLowerCase().indexOf(needle) !== -1;
    });
  }

  /**
   * Ask for the rows of a log that match a term.
   *
   * @param {string} kind  `sessions` or `events`
   * @param {string} term
   * @param {function} onResult
   */
  function logSearch(kind, term, onResult) {
    var website = findWebsite(state.openSiteId);
    if (!website) return;
    var id = encodeURIComponent(website.id);
    var query = statsQuery(rangeWindow()) + '&limit=' + LOG_SEARCH_LIMIT;
    request('/api/websites/' + id + '/' + kind + query).then(function (rows) {
      onResult(searchLogRows(rows, term));
    }).catch(function (error) {
      noteFailure(errorMessage(error), kind);
    });
  }

  /**
   * A breakdown card: a small table of name / value rows.
   *
   * When the card is on a dimension the backend can filter by, every row is a
   * button: clicking it filters the whole view by that value. That is the
   * filter the backend has always had and the dashboard had never used.
   *
   * **The card says what it counts** ⇒ ⇒ ⇒ (a card of page views under the
   * word "visitors" is a card that lies ⇒ ⇒ ⇒) ⇒ ⇒ ⇒, and **the share is the
   * row's share of the total that card counts** ⇒ ⇒ ⇒ (the total is the tile
   * above it ⇒ ⇒ ⇒ — so the reader can add the column up and see what is
   * left ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   *
   * @param {string} title
   * @param {Array} rows
   * @param {string} [dimension]  the key of a filterable dimension
   * @param {string} [iconName]
   * @param {function} [mark]
   * @param {object} [metric]  `{ total, label }` — what the card counts
   * @param {string} [endpoint]  the breakdown's name — the card can search
   * @returns {HTMLElement}
   */
  function breakdownCard(title, rows, dimension, iconName, mark, metric, endpoint) {
    var list = Array.isArray(rows) ? rows : [];

    var card = el('section', { class: 'card' }, []);
    var head = el('h2', { class: 'card-title' }, [
      icon(iconName || 'pages', 'card-icon'),
      el('span', { text: title })
    ]);
    // **The search** ⇒ ⇒ ⇒ (a card with a thousand rows behind it needs a
    // way to find one ⇒ ⇒ ⇒) ⇒ ⇒.
    if (endpoint) {
      head.appendChild(searchBox(title, endpoint, function (term, onResult) {
        breakdownSearch(endpoint, term, onResult);
      }, function (found) {
        paint(found === null ? list : found);
      }));
    }
    if (dimension) {
      head.appendChild(el('span', { class: 'card-note', text: t('site.clickToFilter') }));
    }
    card.appendChild(head);

    if (!list.length) {
      card.appendChild(el('p', { class: 'empty-hint', text: t('site.noData') }));
      return card;
    }

    var table = el('table', { class: 'table' });
    // **The table says what the numbers are** ⇒ ⇒ ⇒ (four cards with the same
    // column and no header ⇒ ⇒ ⇒ — 263 pageviews on one card and 263
    // visitors on the next ⇒ ⇒ ⇒, and nothing said which was which ⇒ ⇒ ⇒).
    //
    // **The share column is only there when there is a total to be a share
    // of** ⇒ ⇒ ⇒ (the custom events have no tile above them ⇒ ⇒ ⇒ — so their
    // card says how many, and nothing more ⇒ ⇒ ⇒).
    var counted = metric || { label: t('metric.visitors'), total: null };
    var headCells = [
      el('th', { scope: 'col', class: 'table-head-empty' }),
      el('th', { scope: 'col', class: 'table-head-value', text: counted.label })
    ];
    if (typeof counted.total === 'number') {
      headCells.push(el('th', { scope: 'col', class: 'table-head-share', text: t('table.share') }));
    }
    table.appendChild(el('thead', {}, [el('tr', {}, headCells)]));
    var tbody = el('tbody');

    var active = dimension ? state.filters[dimension] : null;

    /** Draw the rows — the ones that match, when there is a search. */
    function paint(rows) {
      clear(tbody);
      if (!rows.length) {
        tbody.appendChild(el('tr', {}, [
          el('td', { colspan: headCells.length, class: 'table-empty', text: t('site.noMatch') })
        ]));
        return;
      }
      rows.forEach(function (row) {
        var label = dimension === 'url' ? (row.url || row.name || '') : row.name;
        // "(direct)" is the display name of the empty referrer — it is not a
        // value the filter can ask for.
        var filterable = dimension && label !== '(direct)';

        var tr = el('tr', {
          class: (filterable ? 'is-clickable' : '') + (active && active === label ? ' is-active' : ''),
          title: filterable ? t('shell.filterBy') + label : '',
          onclick: filterable ? function () {
            toggleFilter(dimension, label);
          } : null
        });

        tr.appendChild(el('th', { scope: 'row', class: 'table-name', title: String(label || '') }, [
          mark ? mark(row) : null,
          el('span', { text: shortUrl(label) })
        ]));

        tr.appendChild(cell(num(row.value), 'table-value'));

        // **The share is of the total the card counts** ⇒ ⇒ ⇒ — the tile above
        // it ⇒ ⇒ ⇒ (so the column adds up to the window, and what is left is
        // the tail and the rows the card does not show ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
        //
        // **One decimal, like the change on a tile** ⇒ ⇒ ⇒ (a page with a
        // hundredth of the traffic says 0.4% ⇒ ⇒ ⇒, and it does not say 0%
        // ⇒ ⇒).
        if (typeof counted.total === 'number') {
          var share = counted.total ? (row.value / counted.total) * 100 : 0;
          tr.appendChild(el('td', { class: 'table-share' }, [
            el('span', { class: 'share-cell' }, [
              el('span', { class: 'share-bar' }, [el('span', { style: 'width:' + share + '%' })]),
              el('span', { class: 'share-text', text: share.toFixed(1) + '%' })
            ])
          ]));
        }

        tbody.appendChild(tr);
      });
    }

    paint(list);
    table.appendChild(tbody);
    card.appendChild(table);

    // **A search that is still on keeps its rows** ⇒ ⇒ (the panel redraws
    // itself every thirty seconds ⇒ ⇒ — the term is still in the box ⇒ ⇒,
    // so the rows have to be the ones it found ⇒ ⇒).
    var term = searches[endpoint];
    if (term) breakdownSearch(endpoint, term, paint);

    return card;
  }

  /**
   * Turn a filter on or off, and reload the view.
   * @param {string} dimension
   * @param {string} value
   */
  function toggleFilter(dimension, value) {
    if (state.filters[dimension] === value) {
      delete state.filters[dimension];
    } else {
      state.filters[dimension] = value;
    }
    writeHashState();
    loadSite();
    noteState('a filter changed');
  }

  /**
   * The session log.
   * @param {Array} sessions
   * @returns {HTMLElement}
   */
  function sessionsCard(sessions) {
    var card = el('section', { class: 'card card-wide' }, []);
    var head = el('h2', { class: 'card-title' }, [el('span', { text: t('site.sessions') })]);
    // **The log is a long list** ⇒ ⇒ ⇒ — so it has a search too ⇒ ⇒ ⇒.
    head.appendChild(searchBox(t('site.sessions'), 'log-sessions', function (term, onResult) {
      logSearch('sessions', term, onResult);
    }, function (found) {
      paint(found === null ? sessions : found);
    }));
    card.appendChild(head);

    if (!sessions.length) {
      card.appendChild(el('p', { class: 'empty-hint', text: t('site.noSessions') }));
      return card;
    }

    var table = el('table', { class: 'table table-wide' });
    table.appendChild(el('thead', {}, [
      el('tr', {}, [
        el('th', { scope: 'col', text: t('site.time') }),
        el('th', { scope: 'col', text: t('site.url') }),
        el('th', { scope: 'col', text: t('site.referrer') }),
        el('th', { scope: 'col', text: t('site.browser') }),
        el('th', { scope: 'col', text: t('site.os') }),
        el('th', { scope: 'col', text: t('site.device') }),
        el('th', { scope: 'col', text: t('site.region') }),
        el('th', { scope: 'col', class: 'num', text: t('site.views') }),
        el('th', { scope: 'col', class: 'num', text: t('site.duration') })
      ])
    ]));

    var tbody = el('tbody');

    /** Draw the rows — the ones that match, when there is a search. */
    function paint(rows) {
      clear(tbody);
      if (!rows.length) {
        tbody.appendChild(el('tr', {}, [
          el('td', { colspan: 9, class: 'table-empty', text: t('site.noMatch') })
        ]));
        return;
      }
      rows.forEach(function (session) {
        tbody.appendChild(el('tr', {}, [
          cell(time(session.createdAt), 'nowrap'),
          el('td', { title: String(session.url || '') }, [
            el('span', { class: 'truncate', text: shortUrl(session.url) })
          ]),
          el('td', { title: String(session.referrer || '') }, [
            el('span', { class: 'truncate', text: shortUrl(session.referrer) })
          ]),
          cell(session.browser),
          cell(session.os),
          cell(session.device),
          cell(session.region),
          cell(num(session.views), 'num'),
          cell(duration(session.duration), 'num nowrap')
        ]));
      });
    }

    paint(sessions);
    table.appendChild(tbody);
    card.appendChild(table);
    return card;
  }

  /**
   * The custom event log.
   * @param {Array} events
   * @returns {HTMLElement}
   */
  function eventsCard(events) {
    var card = el('section', { class: 'card card-wide' }, []);
    var head = el('h2', { class: 'card-title' }, [el('span', { text: t('site.eventLog') })]);
    // **The log is a long list** ⇒ ⇒ ⇒ — so it has a search too ⇒ ⇒ ⇒.
    head.appendChild(searchBox(t('site.eventLog'), 'log-events', function (term, onResult) {
      logSearch('events', term, onResult);
    }, function (found) {
      paint(found === null ? events : found);
    }));
    card.appendChild(head);

    if (!events.length) {
      card.appendChild(el('p', { class: 'empty-hint', text: t('site.noEvents') }));
      return card;
    }

    var table = el('table', { class: 'table table-wide' });
    table.appendChild(el('thead', {}, [
      el('tr', {}, [
        el('th', { scope: 'col', text: t('site.time') }),
        el('th', { scope: 'col', text: t('config.name') }),
        el('th', { scope: 'col', text: t('site.url') }),
        el('th', { scope: 'col', text: t('site.data') })
      ])
    ]));

    var tbody = el('tbody');

    /** Draw the rows — the ones that match, when there is a search. */
    function paint(rows) {
      clear(tbody);
      if (!rows.length) {
        tbody.appendChild(el('tr', {}, [
          el('td', { colspan: 4, class: 'table-empty', text: t('site.noMatch') })
        ]));
        return;
      }
      rows.forEach(function (event) {
        tbody.appendChild(el('tr', {}, [
          cell(time(event.createdAt), 'nowrap'),
          cell(event.name),
          el('td', { title: String(event.url || '') }, [
            el('span', { class: 'truncate', text: shortUrl(event.url) })
          ]),
          el('td', { title: String(event.data || '') }, [
            el('span', { class: 'truncate', text: shortUrl(event.data) })
          ])
        ]));
      });
    }

    paint(events);
    table.appendChild(tbody);
    card.appendChild(table);
    return card;
  }

  // --- the export ----------------------------------------------------------

  /**
   * Download what is on the screen as a CSV.
   *
   * The file is built in the browser: nothing is asked of the server, and
   * what comes out is exactly what the reader was looking at.
   *
   * @param {object} website
   * @param {object} data
   */
  function exportCsv(website, data) {
    var rows = [[
      'Section', t('config.name'), 'Value', t('site.time'), t('site.url'), t('site.referrer'), t('site.browser'), t('site.os'),
      t('site.device'), t('site.region'), t('metric.views'), t('site.duration'), t('site.data')
    ]];

    var metrics = [
      [t('metric.pageviews'), data.stats && data.stats.pageviews],
      [t('metric.visitors'), data.stats && data.stats.visitors],
      [t('metric.views'), data.stats && data.stats.views],
      [t('metric.bounces'), data.stats && data.stats.bounces],
      [t('metric.duration'), data.stats && data.stats.visitDuration]
    ];

    metrics.forEach(function (pair) {
      rows.push(['Metrics', pair[0], pair[1] && pair[1].value]);
    });

    var sections = [
      ['Top pages', data.pages, 'url'],
      ['Referrers', data.referrers, 'name'],
      ['Browsers', data.browsers, 'name'],
      ['Operating systems', data.os, 'name'],
      ['Devices', data.devices, 'name'],
      [t('panel.regions'), data.regions, 'name'],
      ['Languages', data.languages, 'name'],
      ['Screens', data.screens, 'name'],
      ['Custom events', data.events, 'name']
    ];

    sections.forEach(function (section) {
      var list = Array.isArray(section[1]) ? section[1] : [];
      list.forEach(function (row) {
        rows.push([section[0], section[2] === 'url' ? (row.url || row.name) : row.name, row.value]);
      });
    });

    (data.sessions || []).forEach(function (session) {
      rows.push([
        t('site.sessions'), session.url || '', session.views, time(session.createdAt), session.url,
        session.referrer, session.browser, session.os, session.device,
        session.region, session.views, session.duration
      ]);
    });

    (data.eventLog || []).forEach(function (event) {
      rows.push([
        t('site.eventLog'), event.name || '', '', time(event.createdAt), event.url, '', '', '', '', '',
        '', '', event.data
      ]);
    });

    var csv = rows.map(function (row) {
      return row.map(function (cellValue) {
        var text = cellValue === null || cellValue === undefined ? '' : String(cellValue);
        if (/[",\n]/.test(text)) return '"' + text.replace(/"/g, '""') + '"';
        return text;
      }).join(',');
    }).join('\n');

    var blob = new Blob(['﻿' + csv], { type: 'text/csv;charset=utf-8' });
    var name = (website.domain || website.name || 'sumimi').replace(/[^a-z0-9.-]+/gi, '-');
    var link = el('a', {
      href: URL.createObjectURL(blob),
      download: 'sumimi-' + name + '-' + state.range + '.csv'
    });
    document.body.appendChild(link);
    link.click();
    document.body.removeChild(link);
  }

  // --- chart ----------------------------------------------------------------

  var SVG_NS = 'http://www.w3.org/2000/svg';

  /**
   * Draw the pageviews timeseries by hand as SVG.
   * No chart library, no canvas: plain paths, ticks and labels.
   * @param {HTMLElement} host
   * @param {Array} series  [{ name, value, date }] — a point may also carry
   *   `label` (what the tooltip says the bucket is) and `noun` (what the
   *   number is called); the telemetry page's chart needs its own words ⇒ ⇒
   * @param {Array} [previous]  the same period before this one
   */
  function drawChart(host, series, previous, kind) {
    if (!host) return;
    chartKind = kind || 'auto';
    clear(host);
    // Remember the data so the chart can be redrawn on resize — **and the
    // kind it was drawn as** ⇒ ⇒ ⇒ (the redraw forgot it ⇒ ⇒ ⇒, so a gauge
    // turned back into a count chart the moment the window moved ⇒ ⇒ ⇒).
    host._sumimiSeries = series;
    host._sumimiPrevious = previous || null;
    host._sumimiKind = chartKind;

    if (!series.length) {
      host.appendChild(el('p', { class: 'empty-hint', text: t('site.noPageviews') }));
      return;
    }

    var width = Math.max(host.clientWidth || 0, 320);
    // The chart fills the box it is given: the site's card is a fixed height,
    // the information screen is whatever is left of the window.
    var height = Math.max(host.clientHeight || 0, 200);
    var pad = { top: 16, right: 16, bottom: 28, left: 52 };

    var svg = document.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('viewBox', '0 0 ' + width + ' ' + height);
    svg.setAttribute('class', 'chart');
    // **The curve fills the box and nothing else** ⇒ ⇒ ⇒ (without the two
    // attributes the drawing had its own size ⇒ ⇒ ⇒ and could be wider than
    // the screen ⇒ ⇒ ⇒ — the newest data was cut off at the edge ⇒ ⇒ ⇒).
    svg.setAttribute('width', '100%');
    svg.setAttribute('height', '100%');
    svg.setAttribute('role', 'img');
    svg.setAttribute('aria-label', t('site.overTime'));
    svg.setAttribute('preserveAspectRatio', 'none');

    // The gradient under the curve: the colour fades out towards the bottom.
    var defs = document.createElementNS(SVG_NS, 'defs');
    var gradient = document.createElementNS(SVG_NS, 'linearGradient');
    gradient.setAttribute('id', 'sumimi-area');
    gradient.setAttribute('x1', '0');
    gradient.setAttribute('y1', '0');
    gradient.setAttribute('x2', '0');
    gradient.setAttribute('y2', '1');
    var stopTop = document.createElementNS(SVG_NS, 'stop');
    stopTop.setAttribute('offset', '0%');
    stopTop.setAttribute('style', 'stop-color: var(--blue); stop-opacity: 0.5');
    var stopBottom = document.createElementNS(SVG_NS, 'stop');
    stopBottom.setAttribute('offset', '100%');
    stopBottom.setAttribute('style', 'stop-color: var(--blue); stop-opacity: 0');
    gradient.appendChild(stopTop);
    gradient.appendChild(stopBottom);
    defs.appendChild(gradient);
    svg.appendChild(defs);

    var values = series.map(function (point) { return Number(point.value) || 0; });
    if (previous && previous.length) {
      previous.forEach(function (point) {
        values.push(Number(point.value) || 0);
      });
    }
    var scale = niceScale(values, chartKind !== 'gauge');

    var max = scale.max;
    var min = scale.min;

    var plotW = width - pad.left - pad.right;
    var plotH = height - pad.top - pad.bottom;

    /** Map a data index to an x pixel. */
    function xAt(index) {
      if (series.length === 1) return pad.left + plotW / 2;
      return pad.left + (index / (series.length - 1)) * plotW;
    }

    /** Map a value to a y pixel. */
    function yAt(value) {
      return pad.top + plotH - ((value - min) / (max - min)) * plotH;
    }

    // --- horizontal grid lines + y-axis labels ---
    // Ticks sit on multiples of the nice step, so they read as round numbers.
    var step = scale.step;
    var firstTick = Math.ceil(min / step) * step;
    var lastTick = null;
    for (var value = firstTick; value <= max + step / 1000; value += step) {
      var y = yAt(value);

      var line = document.createElementNS(SVG_NS, 'line');
      line.setAttribute('x1', String(pad.left));
      line.setAttribute('y1', String(y));
      line.setAttribute('x2', String(width - pad.right));
      line.setAttribute('y2', String(y));
      line.setAttribute('class', 'chart-grid');
      svg.appendChild(line);

      // Skip a label when it would repeat the previous one (small ranges).
      var text = num(Math.round(value));
      if (text === lastTick) continue;
      lastTick = text;

      var label = document.createElementNS(SVG_NS, 'text');
      label.setAttribute('x', String(pad.left - 8));
      label.setAttribute('y', String(y + 4));
      label.setAttribute('class', 'chart-axis');
      label.setAttribute('text-anchor', 'end');
      label.textContent = text;
      svg.appendChild(label);
    }

    // --- the previous period, under the current one ---
    if (previous && previous.length) {
      // **The two periods are drawn on the same slots** ⇒ ⇒ ⇒ (the buckets of
      // one window are not the buckets of the other ⇒ ⇒ ⇒ — one had traffic
      // on every day and the other on half of them ⇒ ⇒ ⇒, and drawing them
      // one after the other stretched the old one to twice the width ⇒ ⇒ ⇒
      // and past the edge of the screen ⇒ ⇒ ⇒).
      var previousPoints = previous.map(function (point, index) {
        var at = series.length > 1 && previous.length > 1
          ? (index / (previous.length - 1)) * (series.length - 1)
          : 0;
        return xAt(at) + ',' + yAt(Number(point.value) || 0);
      });
      var previousLine = document.createElementNS(SVG_NS, 'path');
      previousLine.setAttribute('d', 'M' + previousPoints.join(' L'));
      previousLine.setAttribute('class', 'chart-line is-previous');
      svg.appendChild(previousLine);
    }

    // --- the area under the line ---
    // **One point is a line across the box** ⇒ ⇒ (a curve with one point in
    // it has no width ⇒ ⇒ — so the reader saw nothing where there was
    // traffic ⇒ ⇒) ⇒ ⇒.
    var points = series.length === 1
      ? [pad.left + ',' + yAt(Number(series[0].value) || 0), (pad.left + plotW) + ',' + yAt(Number(series[0].value) || 0)]
      : series.map(function (point, index) {
        return xAt(index) + ',' + yAt(Number(point.value) || 0);
      });

    // **The bars are the shape the reference uses** ⇒ ⇒ ⇒ (a bar per bucket
    // says "how much in this bucket" ⇒ ⇒ ⇒; a line says "how it went" ⇒ ⇒ ⇒ —
    // and the bucket is the unit a reader thinks in ⇒ ⇒ ⇒).
    if (chartKind !== 'gauge' && host._sumimiBars) {
      var slot = plotW / Math.max(1, series.length);
      var bar = Math.max(1, slot * 0.72);
      series.forEach(function (point, index) {
        var x = xAt(index) - bar / 2;
        // **The bar is the visitors with the extra trips on top** ⇒ ⇒ (the
        // people who came, and how many times they came back ⇒ ⇒ — the height
        // of the bar is the visits ⇒ ⇒) ⇒ ⇒.
        var trips = Number(point.value) || 0;
        var visitors = Math.min(Number(point.visitors) || 0, trips);
        var base = pad.top + plotH;

        var people = document.createElementNS(SVG_NS, 'rect');
        people.setAttribute('x', String(x));
        people.setAttribute('y', String(Math.min(yAt(visitors), base)));
        people.setAttribute('width', String(bar));
        people.setAttribute('height', String(Math.max(0, base - yAt(visitors))));
        people.setAttribute('class', 'chart-bar');
        svg.appendChild(people);

        if (trips > visitors) {
          var extra = document.createElementNS(SVG_NS, 'rect');
          extra.setAttribute('x', String(x));
          extra.setAttribute('y', String(Math.min(yAt(trips), base)));
          extra.setAttribute('width', String(bar));
          extra.setAttribute('height', String(Math.max(0, yAt(visitors) - yAt(trips))));
          extra.setAttribute('class', 'chart-bar is-extra');
          svg.appendChild(extra);
        }

        var title = document.createElementNS(SVG_NS, 'title');
        title.textContent = (point.label || bucketLabel(point)) + ' — ' + num(trips) + ' visits, ' +
          num(visitors) + ' visitors';
        people.appendChild(title);
      });
    } else if (chartKind !== 'gauge') {
      var area = document.createElementNS(SVG_NS, 'path');
      area.setAttribute(
        'd',
        'M' + pad.left + ',' + (pad.top + plotH) +
          ' L' + points.join(' L') +
          ' L' + xAt(series.length - 1) + ',' + (pad.top + plotH) + ' Z'
      );
      area.setAttribute('class', 'chart-area');
      area.setAttribute('style', 'fill: url(#sumimi-area); opacity: 1');
      svg.appendChild(area);
    }

    // --- the line itself (not when the bars are) ---
    if (!host._sumimiBars || chartKind === 'gauge') {
      var line = document.createElementNS(SVG_NS, 'path');
      line.setAttribute('d', 'M' + points.join(' L'));
      line.setAttribute('class', 'chart-line');
      svg.appendChild(line);
    }

    // --- the exemplars --- the traces the points stand for ---
    // ⇒ ⇒ **A mark on the chart** ⇒ ⇒ — where the point stood for a trace ⇒
    // ⇒ ⇒ — and clicking it follows the chain ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    series.forEach(function (point, index) {
      var exemplars = point.exemplars || [];
      exemplars.forEach(function (exemplar) {
        var mark = document.createElementNS(SVG_NS, 'circle');
        mark.setAttribute('cx', String(xAt(index)));
        mark.setAttribute('cy', String(pad.top + 6));
        mark.setAttribute('r', '3');
        mark.setAttribute('class', 'chart-exemplar');
        var title = document.createElementNS(SVG_NS, 'title');
        title.textContent = t('otel.exemplar') + ' ' + (exemplar.trace_id || '');
        mark.appendChild(title);
        mark.addEventListener('click', function () {
          if (!exemplar.trace_id) return;
          state.otelTrace = exemplar.trace_id;
          writeHashState();
          otelLoadSpans().then(function () { paintOtel(); });
        });
        svg.appendChild(mark);
      });
    });

    // --- points ---
    series.forEach(function (point, index) {
      var dot = document.createElementNS(SVG_NS, 'circle');
      dot.setAttribute('cx', String(xAt(index)));
      dot.setAttribute('cy', String(yAt(Number(point.value) || 0)));
      dot.setAttribute('r', '2.5');
      dot.setAttribute('class', 'chart-dot');
      var title = document.createElementNS(SVG_NS, 'title');
      // **The dot says what the bucket is, not when it starts** ⇒ ⇒ ⇒ (the
      // raw text said "2026-11-01T00:00:00Z" ⇒ ⇒ ⇒ — and a reader took that
      // for the value of the first of the month ⇒ ⇒ ⇒, while it is the whole
      // month ⇒ ⇒ ⇒). The dot sits on top of the bar ⇒ ⇒ ⇒, so its words are
      // the ones the reader gets ⇒ ⇒ ⇒.
      title.textContent = (point.label || bucketLabel(point)) + ' — ' + num(point.value) +
        ' ' + (point.noun || 'pageviews');
      dot.appendChild(title);
      svg.appendChild(dot);
    });

    // --- x-axis labels (first, middle, last) ---
    // The first and last labels are anchored inwards so they never run off
    // the plot or collide with the y-axis labels.
    var labelIndexes = [0];
    if (series.length > 2) labelIndexes.push(Math.floor((series.length - 1) / 2));
    labelIndexes.push(series.length - 1);

    // With a single point, first and last are the same bucket: label it once.
    if (labelIndexes.length === 2 && labelIndexes[0] === labelIndexes[1]) {
      labelIndexes = [labelIndexes[0]];
    }

    labelIndexes.forEach(function (index, position) {
      var point = series[index];
      var text = document.createElementNS(SVG_NS, 'text');
      text.setAttribute('x', String(xAt(index)));
      text.setAttribute('y', String(height - 8));
      text.setAttribute('class', 'chart-axis');

      if (labelIndexes.length === 1) {
        text.setAttribute('text-anchor', 'middle');
      } else if (position === 0) {
        text.setAttribute('text-anchor', 'start');
      } else if (position === labelIndexes.length - 1) {
        text.setAttribute('text-anchor', 'end');
      } else {
        text.setAttribute('text-anchor', 'middle');
      }

      text.textContent = axisLabel(point.date || point.name, series.length === 1);
      svg.appendChild(text);
    });

    host.appendChild(svg);
    observeBox(host, function () {
      if (host._sumimiSeries) {
        drawChart(host, host._sumimiSeries, host._sumimiPrevious, host._sumimiKind);
      }
    });

    // --- the hover: the crosshair, the point, and the tip ---
    var tip = el('div', { class: 'chart-tip' });
    host.appendChild(tip);

    var cross = document.createElementNS(SVG_NS, 'line');
    cross.setAttribute('class', 'chart-cross');
    cross.setAttribute('y1', String(pad.top));
    cross.setAttribute('y2', String(pad.top + plotH));
    // **The line is hidden by the style, not by an attribute** ⇒ ⇒ ⇒ (the
    // stylesheet says `opacity: 0.9` ⇒ ⇒ ⇒ and a CSS rule beats an SVG
    // attribute ⇒ ⇒ ⇒ — so the crosshair sat at the left of every chart as a
    // dashed line that meant nothing ⇒ ⇒ ⇒).
    cross.style.opacity = '0';
    svg.appendChild(cross);

    var mark = document.createElementNS(SVG_NS, 'circle');
    mark.setAttribute('class', 'chart-mark');
    mark.setAttribute('r', '4');
    mark.setAttribute('opacity', '0');
    svg.appendChild(mark);

    var hide = function () {
      cross.style.opacity = '0';
      mark.setAttribute('opacity', '0');
      tip.classList.remove('is-on');
    };

    /** The index of the bucket under the pointer. */
    var indexAt = function (x) {
      if (series.length === 1) return 0;
      var index = Math.round(((x - pad.left) / plotW) * (series.length - 1));
      if (index < 0) index = 0;
      if (index > series.length - 1) index = series.length - 1;
      return index;
    };

    var show = function (event) {
      var box = host.getBoundingClientRect();
      var index = indexAt(event.clientX - box.left);
      var point = series[index];
      var px = xAt(index);
      var py = yAt(Number(point.value) || 0);

      cross.setAttribute('x1', String(px));
      cross.setAttribute('x2', String(px));
      cross.style.opacity = '1';
      mark.setAttribute('cx', String(px));
      mark.setAttribute('cy', String(py));
      mark.setAttribute('opacity', '1');

      clear(tip);
      tip.appendChild(el('p', { class: 'chart-tip-when', text: bucketLabel(point) }));
      tip.appendChild(el('p', { class: 'chart-tip-value', text: num(point.value) + ' pageviews' }));

      // The same bucket in the period before — the comparison, point by point.
      if (previous && previous[index]) {
        var before = Number(previous[index].value) || 0;
        var value = Number(point.value) || 0;
        var change = before ? ((value - before) / before) * 100 : 0;
        tip.appendChild(el('p', {
          class: 'chart-tip-prev',
          text: t('site.before') + num(before) +
            ' (' + (change > 0 ? '+' : '') + change.toFixed(1) + '%)'
        }));
      }

      tip.classList.add('is-on');

      // The tip sits beside the point, and inside the chart.
      var tipX = px + 16;
      if (tipX + tip.offsetWidth > box.width) tipX = px - tip.offsetWidth - 16;
      tip.style.left = Math.max(4, tipX) + 'px';
      tip.style.top = Math.max(4, py - tip.offsetHeight - 12) + 'px';
    };

    host.addEventListener('mousemove', show);
    host.addEventListener('mouseleave', hide);

    // **A click narrows the window to that bucket** — the window is two
    // numbers, so nothing new is needed on the server.
    host.addEventListener('click', function (event) {
      var box = host.getBoundingClientRect();
      var point = series[indexAt(event.clientX - box.left)];
      var raw = String(point.date || '');
      var at = Date.parse(/[zZ]|[+-]\d{2}:?\d{2}$/.test(raw) ? raw : raw + 'Z');
      if (isNaN(at)) return;
      var span = bucketSpan(granularity(), at);
      state.custom = { start: at, end: at + span };
      state.range = 'custom';
      syncRangeButtons();
      saveView(currentView());
      writeHashState();
      reloadEverything();
    });
  }

  /**
   * How the buckets are cut: **the bucket follows the window.**
   *
   * It is the server's rule, and the frontend keeps to it so the label says
   * the truth about the interval.
   *
   * | the window | the bucket | about how many |
   * | --- | --- | ---: |
   * | two days or less | an hour | 48 |
   * | ninety days or less | a day | 90 |
   * | two years or less | a week | 104 |
   * | longer | a month | 36 |
   *
   * @param {string} [kind]  'minute' — the health screen's samples
   * @returns {string}  'hour', 'day', 'week', 'month' or 'minute'
   */
  function granularity(kind) {
    // **The samples are a minute apart** ⇒ the screen that shows them says so.
    if (kind === 'minute') return 'minute';
    return granularityFor(rangeWindow());
  }

  /**
   * The bucket size of a window — **the server's rule, spelled the same way.**
   * @param {object} window  `{ start, end }` in milliseconds
   * @returns {string}
   */
  function granularityFor(window) {
    var seconds = (window.end - window.start) / 1000;
    if (seconds <= 2 * 86400) return 'hour';
    if (seconds <= 90 * 86400) return 'day';
    if (seconds <= 730 * 86400) return 'week';
    return 'month';
  }

  /** The moment a bucket starts, in milliseconds — null when it is not a date. */
  function bucketAt(point) {
    var raw = String(point.date || point.name || '');
    var at = Date.parse(/[zZ]|[+-]\d{2}:?\d{2}$/.test(raw) ? raw : raw + 'Z');
    return isNaN(at) ? null : at;
  }

  /** The text of a bucket — the shape the server writes. */
  function bucketText(at) {
    var date = new Date(at);
    var pad = function (n) { return (n < 10 ? '0' : '') + n; };
    return date.getUTCFullYear() + '-' + pad(date.getUTCMonth() + 1) + '-' + pad(date.getUTCDate()) +
      'T' + pad(date.getUTCHours()) + ':00:00Z';
  }

  /** The bucket after this one — **a month is a calendar month, not 30 days.** */
  function nextBucket(at, kind) {
    if (kind === 'hour') return at + 60 * 60 * 1000;
    if (kind === 'day') return at + 24 * 60 * 60 * 1000;
    if (kind === 'week') return at + 7 * 24 * 60 * 60 * 1000;
    var date = new Date(at);
    return Date.UTC(
      date.getUTCFullYear(), date.getUTCMonth() + 1, date.getUTCDate(),
      date.getUTCHours(), date.getUTCMinutes(), date.getUTCSeconds()
    );
  }

  /**
   * Fill the gaps of a time series: **the buckets with no rows are zeros.**
   *
   * The server only returns the buckets that have rows ⇒ ⇒ ⇒ so a bar chart
   * would be a row of separate bars ⇒ ⇒ ⇒ ⇒ ⇒ **the strip has to be whole**
   * ⇒ ⇒ ⇒ — and the fill belongs on this side because the window and the
   * bucket size are both known here ⇒ ⇒ ⇒.
   *
   * **The strip is the window** ⇒ ⇒ ⇒ (a period the reader asked for ⇒ ⇒ —
   * "the last thirty days" ⇒ ⇒ — is thirty days long even when the traffic
   * only came on one of them ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — **except when the window is
   * everything** ⇒ ⇒ ⇒ (then it is the data's own extent ⇒ ⇒ ⇒ — the reader
   * asked for everything ⇒ ⇒, and everything began the day the first row was
   * written ⇒ ⇒ ⇒, not on the first of January nineteen seventy ⇒ ⇒ ⇒)
   * ⇒ ⇒ ⇒.
   * @param {Array} series
   * @param {object} window  `{ start, end }` in milliseconds
   * @returns {Array}
   */
  function fillBuckets(series, window) {
    var list = Array.isArray(series) ? series : [];
    var kind = granularityFor(window);

    var values = {};
    var first = null;
    var last = null;
    list.forEach(function (point) {
      var at = bucketAt(point);
      if (at === null) return;
      values[at] = (values[at] || 0) + (Number(point.value) || 0);
      if (first === null || at < first) first = at;
      if (last === null || at > last) last = at;
    });

    var start = bucketStart(window.start, kind);
    var end = bucketStart(window.end - 1, kind);

    // **The window of everything is the data's own extent** ⇒ ⇒ — and there
    // is no extent when nothing was ever written ⇒ ⇒ (a site nobody has
    // visited has no chart ⇒ ⇒ — fifty-six years of zeroes is not a chart,
    // it is a lie about the years before the instance existed ⇒ ⇒) ⇒ ⇒.
    if (window.everything) {
      if (first === null) return [];
      start = bucketStart(first, kind);
    }

    var filled = [];
    for (var at = start; at <= end; at = nextBucket(at, kind)) {
      var text = bucketText(at);
      filled.push({ name: text, value: values[at] || 0, date: text });
    }
    return filled;
  }

  /**
   * The bucket a moment falls into — **the start of it.**
   *
   * **The week starts on Monday** ⇒ ⇒ (the server's rule ⇒ ⇒) ⇒ ⇒, and the
   * month starts on its first day ⇒ ⇒ ⇒ — the same way the server cuts them
   * ⇒ ⇒ ⇒, so the buckets of the window are the buckets of the data ⇒ ⇒ ⇒.
   *
   * @param {number} at
   * @param {string} kind
   * @returns {number}
   */
  function bucketStart(at, kind) {
    if (kind === 'hour') return Math.floor(at / 3600000) * 3600000;
    if (kind === 'day') return Math.floor(at / 86400000) * 86400000;
    var date = new Date(at);
    if (kind === 'week') {
      return Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), date.getUTCDate()) -
        ((date.getUTCDay() + 6) % 7) * 86400000;
    }
    return Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), 1);
  }

  /** How long a bucket lasts — the window a click on it opens. */
  function bucketSpan(kind, at) {
    if (kind === 'hour') return 60 * 60 * 1000;
    if (kind === 'day') return 24 * 60 * 60 * 1000;
    if (kind === 'week') return 7 * 24 * 60 * 60 * 1000;
    var date = new Date(at);
    return Date.UTC(date.getUTCFullYear(), date.getUTCMonth() + 1, 1) -
      Date.UTC(date.getUTCFullYear(), date.getUTCMonth(), 1);
  }

  /**
   * The label of a bucket: when it was, and how long it was.
   * @param {object} point
   * @returns {string}
   */
  function bucketLabel(point) {
    var raw = String(point.date || point.name || '');
    var date = new Date(/[zZ]|[+-]\d{2}:?\d{2}$/.test(raw) ? raw : raw + 'Z');
    if (isNaN(date.getTime())) return raw;

    // **The interval**: an hour, a day, a week, a month, or a minute.
    if (chartKind === 'minute') {
      return date.toLocaleString('en-US', {
        month: 'short', day: '2-digit', hour: '2-digit', minute: '2-digit'
      }) + ' — one minute';
    }
    if (granularity() === 'hour') {
      return date.toLocaleString('en-US', {
        weekday: 'short', month: 'short', day: '2-digit',
        hour: '2-digit', minute: '2-digit'
      }) + ' — one hour';
    }
    if (granularity() === 'week') {
      return date.toLocaleDateString('en-US', {
        weekday: 'short', month: 'short', day: '2-digit', year: 'numeric'
      }) + ' — one week';
    }
    if (granularity() === 'month') {
      return date.toLocaleDateString('en-US', {
        month: 'short', year: 'numeric'
      }) + ' — one month';
    }
    return date.toLocaleDateString('en-US', {
      weekday: 'short', month: 'short', day: '2-digit', year: 'numeric'
    }) + ' — one day';
  }

  /**
   * Draw the little curve on a screen of the wall: no axes, no labels.
   * @param {HTMLElement} host
   * @param {Array} series
   */
  function drawSpark(host, series) {
    if (!host) return;
    clear(host);

    if (!series || !series.length) {
      host.appendChild(el('p', { class: 'mini-empty', text: t('site.noPageviews') }));
      return;
    }

    // **The curve is drawn in the box it is given** ⇒ ⇒ ⇒ (it used to be
    // drawn in a fixed 320×92 and stretched to fit ⇒ ⇒ ⇒ — so the same data
    // was a different shape on the wall and on the television ⇒ ⇒ ⇒).
    var width = Math.max(host.clientWidth || 0, 120);
    var height = Math.max(host.clientHeight || 0, 40);
    var pad = { top: 6, right: 2, bottom: 6, left: 2 };

    var svg = document.createElementNS(SVG_NS, 'svg');
    svg.setAttribute('viewBox', '0 0 ' + width + ' ' + height);
    svg.setAttribute('class', 'chart');
    svg.setAttribute('width', '100%');
    svg.setAttribute('height', '100%');
    svg.setAttribute('preserveAspectRatio', 'none');
    svg.setAttribute('aria-hidden', 'true');

    var values = series.map(function (point) { return Number(point.value) || 0; });
    var max = Math.max.apply(null, values) || 1;

    var plotW = width - pad.left - pad.right;
    var plotH = height - pad.top - pad.bottom;

    function xAt(index) {
      if (series.length === 1) return pad.left + plotW / 2;
      return pad.left + (index / (series.length - 1)) * plotW;
    }

    function yAt(value) {
      return pad.top + plotH - (value / max) * plotH;
    }

    var points = series.map(function (point, index) {
      return xAt(index) + ',' + yAt(Number(point.value) || 0);
    });

    var area = document.createElementNS(SVG_NS, 'path');
    area.setAttribute(
      'd',
      'M' + pad.left + ',' + (pad.top + plotH) +
        ' L' + points.join(' L') +
        ' L' + xAt(series.length - 1) + ',' + (pad.top + plotH) + ' Z'
    );
    area.setAttribute('class', 'chart-area');
    svg.appendChild(area);

    var line = document.createElementNS(SVG_NS, 'path');
    line.setAttribute('d', 'M' + points.join(' L'));
    line.setAttribute('class', 'chart-line');
    svg.appendChild(line);

    host.appendChild(svg);
    host._sumimiSpark = series;
    observeBox(host, function () {
      if (host._sumimiSpark) drawSpark(host, host._sumimiSpark);
    });
  }

  /**
   * Round a value range out to friendly tick bounds (0, 5, 10, 25, 50, 100, ...).
   * @param {Array<number>} values
   * @returns {{min: number, max: number, step: number}}
   */
  function niceScale(values, fromZero) {
    var max = Math.max.apply(null, values);
    var min = Math.min.apply(null, values);

    if (!isFinite(max) || !isFinite(min)) return { min: 0, max: 1, step: 0.25 };
    if (max === min) {
      // A flat series: give it headroom above the value.
      if (max <= 0) return { min: 0, max: 1, step: 0.25 };
      min = fromZero === false ? max * 0.9 : 0;
      max = max * 1.2;
    }

    // **Counts start at zero** ⇒ ⇒ ⇒ (a gauge does not ⇒ ⇒ ⇒ — the memory
    // sits at 330 MB of a 400 scale ⇒ ⇒ ⇒ and the curve is a solid block ⇒
    // ⇒ ⇒ instead of a line ⇒ ⇒ ⇒).
    if (fromZero !== false && min > 0) min = 0;

    var span = max - min;
    var step = niceStep(span / 4);
    var niceMin = Math.floor(min / step) * step;
    var niceMax = Math.ceil(max / step) * step;

    if (niceMax === niceMin) niceMax = niceMin + step;

    return { min: niceMin, max: niceMax, step: step };
  }

  /**
   * Round a raw step up to the nearest 1, 2, 5 or 10 times a power of ten.
   * @param {number} raw
   * @returns {number}
   */
  function niceStep(raw) {
    if (!isFinite(raw) || raw <= 0) return 1;
    var magnitude = Math.pow(10, Math.floor(Math.log(raw) / Math.LN10));
    var scaled = raw / magnitude;
    var step;
    if (scaled <= 1) step = 1;
    else if (scaled <= 2) step = 2;
    else if (scaled <= 5) step = 5;
    else step = 10;
    return step * magnitude;
  }

  /**
   * A short axis label for a bucket such as `2026-11-03T18:00:00Z`.
   * @param {string} value
   * @param {boolean} single
   * @returns {string}
   */
  function axisLabel(value, single) {
    if (!value) return '';
    var text = String(value);
    var date = new Date(/[zZ]|[+-]\d{2}:?\d{2}$/.test(text) ? text : text + 'Z');
    if (isNaN(date.getTime())) return text.slice(0, 10);

    if (single) {
      return date.toLocaleString('en-US', { month: 'short', day: '2-digit', hour: '2-digit', minute: '2-digit' });
    }

    // **The samples are a minute apart** ⇒ the axis says the time.
    if (chartKind === 'minute' || chartKind === 'gauge') {
      // **The time, not the date and the time** ⇒ ⇒ ⇒ (two hours of samples
      // do not need the date three times over ⇒ ⇒ ⇒ — and the labels were
      // long enough to lie on top of each other ⇒ ⇒ ⇒).
      return date.toLocaleTimeString('en-US', { hour: '2-digit', minute: '2-digit' });
    }
    // Hourly buckets get a time, the others a date.
    if (granularity() === 'hour') {
      return date.toLocaleString('en-US', { month: 'short', day: '2-digit', hour: '2-digit' });
    }
    // **A month is named by its month and its year** ⇒ ⇒ ⇒ (the year alone
    // would leave twelve buckets saying the same thing ⇒ ⇒ ⇒ — and the month
    // alone would leave three years saying the same thing ⇒ ⇒ ⇒).
    if (granularity() === 'month') {
      return date.toLocaleDateString('en-US', { month: 'short', year: 'numeric' });
    }
    // **The year is the unit when the window is about years** ⇒ ⇒ ⇒ (and it
    // is written in full ⇒ ⇒ ⇒ — "Dec 15, 23" reads as a day, not a year ⇒
    // ⇒ ⇒).
    var span = rangeWindow();
    var years = (span.end - span.start) / (365.25 * 24 * 60 * 60 * 1000);
    if (years > 1.2) {
      return date.toLocaleDateString('en-US', { year: 'numeric' });
    }
    // **A window that crosses a year says the year** ⇒ ⇒ ⇒ (a ninety-day
    // window can straddle New Year ⇒ ⇒ ⇒).
    if (crossesAYear()) {
      return date.toLocaleDateString('en-US', { month: 'short', year: 'numeric' });
    }
    return date.toLocaleDateString('en-US', { month: 'short', day: '2-digit' });
  }

  /**
   * Does the window on screen reach over a year?
   * @returns {boolean}
   */
  function crossesAYear() {
    var window = rangeWindow();
    var from = new Date(window.start).getFullYear();
    var to = new Date(window.end - 1).getFullYear();
    return from !== to;
  }

  // --- boot -----------------------------------------------------------------

  /**
   * Give the tab the Sumimi paw as its favicon.
   * The icon is an inline SVG data URI: no file, no network request.
   */
  function installFavicon() {
    var svg =
      "<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 32 32'>" +
      "<g fill='%23b4520d'>" +
      "<ellipse cx='8.4' cy='11.5' rx='3.1' ry='3.9'/>" +
      "<ellipse cx='14' cy='8.2' rx='3' ry='4.2'/>" +
      "<ellipse cx='20.4' cy='9' rx='3' ry='4'/>" +
      "<ellipse cx='25' cy='13.6' rx='2.8' ry='3.5'/>" +
      "<path d='M16 15.4c4.6 0 8.3 3.3 8.3 7.1 0 3.1-2.5 4.9-5.5 4.9-1 0-1.9-.3-2.8-.3s-1.8.3-2.8.3c-3 0-5.5-1.8-5.5-4.9 0-3.8 3.7-7.1 8.3-7.1z'/>" +
      "</g></svg>";

    var link = document.querySelector('link[rel~="icon"]');
    if (!link) {
      link = document.createElement('link');
      link.setAttribute('rel', 'icon');
      document.head.appendChild(link);
    }
    link.setAttribute('type', 'image/svg+xml');
    link.setAttribute('href', 'data:image/svg+xml,' + svg);
  }

  /** Apply the theme: `dark` or `light`. */
  function applyTheme(theme) {
    document.documentElement.setAttribute('data-theme', theme === 'light' ? 'light' : 'dark');
  }

  /** Reload everything the window and the filters changed. */
  function reloadEverything() {
    writeHashState();
    // **The page that is open is the page that reloads** ⇒ ⇒ ⇒ (the reload
    // used to fall back to the wall ⇒ ⇒ ⇒ — so the health page turned into
    // the wall thirty seconds after it opened ⇒ ⇒ ⇒).
    if (state.tv) {
      loadTv();
    } else if (state.view === 'uptime') {
      uptime.openUptime();
    } else if (state.view === 'otel') {
      openOtel();
    } else if (state.view === 'status') {
      loadStatus().then(refreshStatus);
    } else if (state.view === 'sessions' || state.view === 'events') {
      renderLog(state.view);
      loadLog(state.view);
    } else if (state.view === 'settings' && state.openSiteId) {
      openConfig(state.openSiteId);
    } else if (state.view === 'settings') {
      openInstance();
    } else if (state.openSiteId) {
      loadSite();
    } else {
      loadWall();
    }
    scheduleRefresh();
  }

  /** Clear the session and go back to the login screen. */
  function handleUnauthorized() {
    clearToken();
    state.token = null;
    state.user = null;
    closeSite();
    renderLogin(t('login.expired'));
  }

  /**
   * Start the app: try the stored token, else show the login screen.
   */
  function start() {
    var token = readToken();
    if (token) {
      state.token = token;
      request('/api/auth/refresh', { method: 'POST' })
        .then(function (result) {
          state.token = result.token || state.token;
          state.user = result.user || null;
          writeToken(state.token);
          enterDashboard();
        })
        .catch(function (error) {
          if (error instanceof ApiError && error.status === 401) {
            handleUnauthorized();
            return;
          }
          clearToken();
          state.token = null;
          renderLogin(errorMessage(error));
        });
    } else {
      renderLogin('');
    }
  }

  /**
   * Which entry of the bar says "you are here" — **the rule, in one place.**
   *
   * **One thing says it** ⇒ ⇒ ⇒ (the wall said it while the website's page
   * said it too ⇒ ⇒ ⇒ — so the reader could not tell which page he was on
   * ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   *
   * **The overview is active only when the overview is what is on the
   * screen** ⇒ ⇒ ⇒ (a website's page is that website's own entry ⇒ ⇒ ⇒)
   * ⇒ ⇒ ⇒ — **and the global settings are the instance's** ⇒ ⇒ ⇒ (a
   * website's settings are that website's page ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   *
   * @param {string} view
   * @returns {boolean}
   */
  function sideActive(view) {
    if (view === 'wall') return state.view === 'wall' && !state.openSiteId;
    if (view === 'org') return state.view === 'org';
    return state.view === view && !state.openSiteId;
  }

  /**
   * Say in the bar where the reader is.
   *
   * **The bar is not rebuilt when the page changes** ⇒ ⇒ ⇒ (it is rebuilt
   * when the websites arrive ⇒ ⇒ ⇒ — and a reader who clicked a website ⇒
   * ⇒ ⇒ saw the bar still saying the page he had left ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
   */
  function syncSide() {
    Array.prototype.forEach.call(document.querySelectorAll('.side-link'), function (node) {
      var on = sideActive(node.getAttribute('data-view'));
      node.classList.toggle('is-active', on);
      if (on) node.setAttribute('aria-current', 'page');
      else node.removeAttribute('aria-current');
    });
    Array.prototype.forEach.call(document.querySelectorAll('.side-site'), function (node) {
      var id = node.getAttribute('data-site');
      node.classList.toggle('is-active', !!id && id === state.openSiteId);
    });
  }

  /** Render the shell and load the wall. */
  function enterDashboard() {
    language = readLanguage();
    applyTheme(readTheme());
    state.views = readViews();
    state.sideOff = readSide();
    renderShell();
    // **The instance's debug mode** ⇒ ⇒ — it turns the trace on ⇒ ⇒ (the
    // console is where it goes ⇒ ⇒).
    //
    // **And it is asked for before the first page opens** ⇒ ⇒ ⇒ (the answer
    // came after ⇒ ⇒ ⇒ — so the first thing the page did was never in the
    // log ⇒ ⇒ ⇒, and a test that waits for the log waits for the second
    // thing ⇒ ⇒ ⇒).
    var debug = request('/api/debug').then(function (result) {
      state.debug = !!(result && result.enabled);
      traceOn = state.debug;
      if (state.debug) {
        trace('the debug mode is on');
        renderShell();
      }
    }).catch(function () {
      /* an instance without the endpoint simply has no debug mode */
    });
    readHashState();
    // **The page in the address is the one that opens** — and `/uptime` and
    // `/otel` are their own addresses (a page of its own, not a view inside
    // the panel's).
    //
    // **The hash has the last word** — when the address named the page
    // itself, the path does not (the test was `!state.view`, and the view is
    // the wall until something says otherwise, so the path was never read).
    if (!hashView && /\/uptime\/?$/.test(window.location.pathname)) {
      state.view = 'uptime';
    }
    // **A monitor has its own page** — `/uptime/<id>` (Kuma's shape: the bar
    // on the left stays, the right becomes that monitor). The uptime's file
    // reads the path.
    if (!hashView && /\/uptime\//.test(window.location.pathname || '')) {
      state.view = 'uptime';
      if (uptime.readPath) uptime.readPath();
    }
    // **The maintenance windows have their own page.**
    if (/\/uptime\/maintenance\/?$/.test(window.location.pathname || '')) {
      state.view = 'uptime';
    }
    if (!hashView && /\/otel\/?$/.test(window.location.pathname)) {
      state.view = 'otel';
    }
    startClock();

    // **The page in the address is the one that opens** ⇒ ⇒ ⇒ (the wall was
    // loaded first ⇒ ⇒ ⇒ — so the health page was the wall until the wall's
    // own load finished ⇒ ⇒ ⇒, and on a slow instance it stayed the wall
    // for a while ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    debug.then(function () {
    if (state.view === 'uptime') {
      if (/\/uptime\/maintenance\/?$/.test(window.location.pathname || '')) {
        uptime.renderUptimeMaintenance();
      } else {
        uptime.openUptime();
        scheduleRefresh();
      }
    } else if (state.view === 'otel') {
      openOtel();
      scheduleRefresh();
    } else if (state.view === 'org') {
      openOrg(state.orgId);
    } else if (state.view === 'status') {
      openStatus();
      scheduleRefresh();
    } else {
    loadWall().then(function () {
      if (state.tv) {
        // The information screen without a website shows the first one; the
        // rotation moves on from there.
        var site = state.openSiteId ? findWebsite(state.openSiteId) : null;
        if (!site && state.websites.length) site = state.websites[0];
        if (site) {
          openTv(site.id);
          return;
        }
      }
      if (state.view === 'settings' && state.openSiteId && findWebsite(state.openSiteId)) {
        // **The settings of one website** ⇒ ⇒ ⇒ (the instance's settings are
        // the other page ⇒ ⇒ ⇒ — the address says which one is meant ⇒ ⇒ ⇒).
        openConfig(state.openSiteId);
      } else if (state.openSiteId && findWebsite(state.openSiteId)) {
        openSite(state.openSiteId);
      } else if (state.view === 'uptime') {
        uptime.openUptime();
      } else if (state.view === 'otel') {
        openOtel();
      } else if (state.view === 'status') {
        // **A link to a page opens that page** ⇒ ⇒ ⇒ (#view=status used to
        // show the wall ⇒ ⇒ ⇒ — the address said one thing and the screen
        // said another ⇒ ⇒ ⇒, and a link you share is a link that lies).
        openStatus();
      } else if (state.view === 'settings') {
        openInstance();
      }
      scheduleRefresh();
    });
    }
    });
  }

  // --- the events ----------------------------------------------------------

  // The hash holds the state; a change to it is a change to what is on screen.
  window.addEventListener('hashchange', function () {
    state.filters = {};
    state.custom = null;
    state.range = '7d';
    state.cols = null;
    state.compare = true;
    state.openSiteId = null;
    state.tv = false;
    // **The telemetry page's own state** ⇒ ⇒ — the address says what is
    // chosen ⇒ ⇒ ⇒.
    state.otelView = '*';
    state.otelViewStates = {};
    state.otelSeverities = [];
    state.otelSearch = '';
    state.otelMetric = '';
    state.otelPanel = 'logs';
    readHashState();
    syncRangeButtons();

    // **The page the address says is the page that opens** ⇒ ⇒ ⇒ (the
    // handler used to fall back to the wall ⇒ ⇒ ⇒ — so the health page
    // turned back into the wall the moment the refresh wrote the hash ⇒ ⇒ ⇒,
    // and the same happened to the settings page ⇒ ⇒ ⇒).
    if (state.openSiteId) {
      openSite(state.openSiteId);
    } else if (state.view === 'uptime') {
      uptime.openUptime();
    } else if (state.view === 'otel') {
      openOtel();
    } else if (state.view === 'status') {
      openStatus();
    } else if (state.view === 'settings') {
      openInstance();
    } else {
      closeSite();
      loadWall();
    }
  });

  // **Clicking outside closes the menus** ⇒ ⇒ ⇒ (a menu that only closes
  // when you click it again is a menu that holds you ⇒ ⇒ ⇒).
  document.addEventListener('click', function (event) {
    var open = document.querySelectorAll(
      'details[open].range-menu, details[open].more-menu, details[open].marked-select, details[open].range-custom'
    );
    Array.prototype.forEach.call(open, function (node) {
      if (node.contains(event.target)) return;
      node.removeAttribute('open');
    });
  });

  // Escape closes the site view.
  document.addEventListener('keydown', function (event) {
    if (event.key !== 'Escape') return;
    if (state.openSiteId && !state.tv) {
      closeSite();
    } else if (state.tv) {
      closeTv();
    }
  });

  // Redraw the chart when the window changes size.
  var resizeTimer = null;
  window.addEventListener('resize', function () {
    if (resizeTimer) window.clearTimeout(resizeTimer);
    resizeTimer = window.setTimeout(function () {
      var host = document.getElementById('sumimi-chart');
      if (host && host._sumimiSeries) drawChart(host, host._sumimiSeries, host._sumimiPrevious);
      // **The telemetry page's own curve is drawn again too** ⇒ ⇒ ⇒ (it is
      // drawn in the box it is given ⇒ ⇒ ⇒ and the box changed ⇒ ⇒ ⇒).
      var otelHost = document.getElementById('sumimi-otel-chart');
      if (otelHost && otelHost._sumimiSeries) {
        drawChart(otelHost, otelHost._sumimiSeries, otelHost._sumimiPrevious, otelHost._sumimiKind);
      }
      // **The curves of the wall are drawn again too** ⇒ ⇒ ⇒ (they are drawn
      // in the box they are given ⇒ ⇒ ⇒ and the box changed ⇒ ⇒ ⇒).
      var sparks = document.querySelectorAll('.screen-chart');
      for (var i = 0; i < sparks.length; i++) {
        if (sparks[i]._sumimiSpark) drawSpark(sparks[i], sparks[i]._sumimiSpark);
      }
    }, 150);
  });

  /**
   * **The uptime file** — the monitoring half of the dashboard, in a file of
   * its own. It is mounted here, and the app calls into it through the few
   * functions it hands back.
   */
  var uptime = {
    openUptime: function () {},
    loadUptime: function () {},
    paintUptime: function () {},
    renderUptime: function () {},
    uptimeBuckets: function () { return []; }
  };

  function mountUptime() {
    if (!window.SumimiUptime) return;
    window.SumimiUptime.mount({
      el: el,
      t: t,
      request: request,
      state: state,
      trace: trace,
      num: num,
      latency: latency,
      clear: clear,
      writeHashState: writeHashState,
      renderShell: renderShell,
      syncTitle: syncTitle,
      scheduleRefresh: scheduleRefresh,
      rangeWindow: rangeWindow,
      granularityFor: granularityFor,
      bucketStart: bucketStart,
      nextBucket: nextBucket,
      momentLabel: momentLabel,
      errorMessage: errorMessage,
      getWallRoot: function () { return wallRoot; },
      ready: function (parts) {
        uptime = parts;
      }
    });
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', function () {
      installFavicon();
      mountUptime();
      installDebugObject();
      start();
    });
  } else {
    installFavicon();
    mountUptime();
    installDebugObject();
    start();
  }
})();
