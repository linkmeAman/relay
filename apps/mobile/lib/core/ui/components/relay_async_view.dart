import 'package:material_ui/material_ui.dart';

import 'relay_empty_view.dart';
import 'relay_error_view.dart';
import 'relay_loading_view.dart';

/// Picks the loading, error or data state for an async screen (UID-017).
///
/// It takes plain values instead of a Riverpod `AsyncValue` so `core/ui` keeps
/// its import boundary (UIA-011, UIA-012): a screen reads the provider and
/// passes `async.isLoading`, `async.hasError` and `async.valueOrNull` in.
class RelayAsyncView<T> extends StatelessWidget {
  const RelayAsyncView({
    super.key,
    required this.loading,
    required this.hasError,
    required this.data,
    required this.builder,
    required this.loadingLabel,
    required this.errorMessage,
    this.onRetry,
    this.retryLabel,
    this.empty,
    this.emptyBuilder,
  });

  final bool loading;
  final bool hasError;
  final T? data;
  final Widget Function(BuildContext context, T data) builder;
  final String loadingLabel;
  final String errorMessage;
  final VoidCallback? onRetry;
  final String? retryLabel;

  /// Decides whether [data] counts as empty, e.g. an empty list.
  final bool Function(T data)? empty;
  final WidgetBuilder? emptyBuilder;

  @override
  Widget build(BuildContext context) {
    if (loading && data == null) return RelayLoadingView(label: loadingLabel);
    if (hasError && data == null) {
      return RelayErrorView(
        message: errorMessage,
        onRetry: onRetry,
        retryLabel: retryLabel,
      );
    }
    final value = data;
    if (value == null) {
      return RelayErrorView(
        message: errorMessage,
        onRetry: onRetry,
        retryLabel: retryLabel,
      );
    }
    final isEmpty = empty?.call(value) ?? false;
    if (isEmpty && emptyBuilder != null) return emptyBuilder!(context);
    if (isEmpty) {
      return RelayEmptyView.icon(
        icon: Icons.inbox_rounded,
        title: loadingLabel,
        message: errorMessage,
      );
    }
    return builder(context, value);
  }
}
