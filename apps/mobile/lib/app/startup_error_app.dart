import 'package:material_ui/material_ui.dart';

import '../core/l10n/app_localizations.dart';
import '../core/ui/components/relay_error_view.dart';
import '../core/ui/theme/app_theme.dart';
import 'bootstrap.dart';

/// Holds the startup attempt so a failure can be retried without restarting.
class StartupGate extends StatefulWidget {
  const StartupGate({
    super.key,
    required this.bootstrap,
    required this.appBuilder,
  });

  final Future<AppServices> Function() bootstrap;
  final Widget Function(AppServices) appBuilder;

  @override
  State<StartupGate> createState() => _StartupGateState();
}

class _StartupGateState extends State<StartupGate> {
  late Future<AppServices> _startup;

  @override
  void initState() {
    super.initState();
    _startup = widget.bootstrap();
  }

  @override
  Widget build(BuildContext context) => FutureBuilder<AppServices>(
    future: _startup,
    builder: (context, snapshot) {
      if (snapshot.hasError) {
        return StartupErrorApp(
          onRetry: () => setState(() {
            _startup = widget.bootstrap()..ignore();
          }),
        );
      }
      if (snapshot.hasData) return widget.appBuilder(snapshot.requireData);
      return MaterialApp(
        theme: AppTheme.light(),
        darkTheme: AppTheme.dark(),
        home: const Scaffold(body: Center(child: CircularProgressIndicator())),
      );
    },
  );
}

class StartupErrorApp extends StatelessWidget {
  const StartupErrorApp({super.key, required this.onRetry});

  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) => MaterialApp(
    localizationsDelegates: AppLocalizations.localizationsDelegates,
    supportedLocales: AppLocalizations.supportedLocales,
    theme: AppTheme.light(),
    darkTheme: AppTheme.dark(),
    home: Scaffold(
      body: SafeArea(
        child: Center(
          child: SingleChildScrollView(
            child: Builder(
              builder: (context) {
                final l10n = AppLocalizations.of(context);
                return RelayErrorView(
                  title: l10n.startupErrorTitle,
                  message: l10n.startupErrorBody,
                  retryLabel: l10n.startupErrorRetry,
                  onRetry: onRetry,
                );
              },
            ),
          ),
        ),
      ),
    ),
  );
}
