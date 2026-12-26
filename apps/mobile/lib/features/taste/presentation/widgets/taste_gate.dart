import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../core/errors/relay_error_text.dart';
import '../../../../core/errors/relay_failure.dart';
import '../../../../core/l10n/app_localizations.dart';
import '../../../../core/ui/components/relay_error_view.dart';
import '../../../../core/ui/components/relay_loading_view.dart';
import '../../../../core/ui/components/relay_scaffold.dart';
import '../../application/taste_access_controller.dart';
import '../../domain/taste_models.dart';
import '../screens/taste_hub_screen.dart';
import '../taste_routes.dart';
import 'taste_actions.dart';

/// Builds a page only while the access of this person is a [T]. A link to any
/// other page shows what the first screen shows, such as the not-available
/// page, and loads nothing else (ADR-066).
class TasteGate<T extends TasteAccess> extends ConsumerWidget {
  const TasteGate({
    super.key,
    required this.title,
    required this.topBanner,
    required this.builder,
  });

  final String title;
  final Widget? topBanner;
  final Widget Function(BuildContext context, T access, bool changing) builder;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final state = ref.watch(tasteAccessProvider);
    final closed = switch (state) {
      TasteAccessLoading() => false,
      TasteAccessFailed() => true,
      TasteAccessReady(:final access) => access is! T,
    };
    // A page that may not be seen goes back to the first one, which has the
    // bar (ADR-066, ADR-067). A hidden or covered page waits until it is shown
    // again. The first page is the one that asks for any access.
    if (closed &&
        T != TasteAccess &&
        TickerMode.valuesOf(context).enabled &&
        (ModalRoute.isCurrentOf(context) ?? false)) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (context.mounted) context.go(TasteRoutes.hub);
      });
    }
    return switch (state) {
      TasteAccessLoading() => TasteMessagePage(
        title: title,
        topBanner: topBanner,
        child: const TasteLoadingView(),
      ),
      TasteAccessFailed(:final failure) => TasteMessagePage(
        title: title,
        topBanner: topBanner,
        child: TasteErrorView(
          failure,
          onRetry: () => ref.read(tasteAccessProvider.notifier).reload(),
        ),
      ),
      TasteAccessReady(:final T access, :final changing) => builder(
        context,
        access,
        changing,
      ),
      TasteAccessReady() => TasteHubScreen(topBanner: topBanner),
    };
  }
}

/// A page with nothing but a message in its middle (UID-017).
class TasteMessagePage extends StatelessWidget {
  const TasteMessagePage({
    super.key,
    required this.title,
    required this.topBanner,
    required this.child,
  });

  final String title;
  final Widget? topBanner;
  final Widget child;

  @override
  Widget build(BuildContext context) => RelayScaffold(
    title: title,
    topBanner: topBanner,
    scroll: false,
    child: Center(child: SingleChildScrollView(child: child)),
  );
}

class TasteLoadingView extends StatelessWidget {
  const TasteLoadingView({super.key});

  @override
  Widget build(BuildContext context) =>
      RelayLoadingView(label: AppLocalizations.of(context).tasteLoading);
}

class TasteErrorView extends StatelessWidget {
  const TasteErrorView(this.failure, {super.key, required this.onRetry});

  final RelayFailure failure;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) => RelayErrorView(
    message: tasteFailureText(AppLocalizations.of(context), failure),
    // "Not found" here means closed: reading again shows what is open now.
    onRetry:
        relayFailureRetryable(failure) ||
            failure.code == RelayErrorCode.notFound
        ? onRetry
        : null,
  );
}
