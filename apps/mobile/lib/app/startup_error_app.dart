import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../core/l10n/app_localizations.dart';
import '../core/ui/components/relay_error_view.dart';
import '../core/ui/theme/app_theme.dart';
import '../core/ui/theme/relay_look.dart';
import 'bootstrap.dart';
import 'screens/boot_screen.dart';

/// Holds the startup attempt so a failure can be retried without restarting.
class StartupGate extends StatefulWidget {
  const StartupGate({
    super.key,
    required this.bootstrap,
    required this.appBuilder,
    this.look = RelayLook.fresh,
  });

  final RelayLook look;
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
          look: widget.look,
          onRetry: () => setState(() {
            _startup = widget.bootstrap()..ignore();
          }),
        );
      }
      if (snapshot.hasData) return widget.appBuilder(snapshot.requireData);
      return MaterialApp(
        localizationsDelegates: AppLocalizations.localizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: AppTheme.forLook(widget.look),
        builder: (context, child) => AnnotatedRegion<SystemUiOverlayStyle>(
          value: AppTheme.overlayFor(Theme.of(context).colorScheme),
          child: child!,
        ),
        home: const BootScreen(),
      );
    },
  );
}

class StartupErrorApp extends StatelessWidget {
  const StartupErrorApp({
    super.key,
    required this.onRetry,
    this.look = RelayLook.fresh,
  });

  final RelayLook look;

  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) => MaterialApp(
    localizationsDelegates: AppLocalizations.localizationsDelegates,
    supportedLocales: AppLocalizations.supportedLocales,
    theme: AppTheme.forLook(look),
    builder: (context, child) => AnnotatedRegion<SystemUiOverlayStyle>(
      value: AppTheme.overlayFor(Theme.of(context).colorScheme),
      child: child!,
    ),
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
