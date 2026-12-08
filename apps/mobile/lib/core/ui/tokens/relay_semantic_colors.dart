import 'package:material_ui/material_ui.dart';

/// Color roles beyond Material's [ColorScheme]: status colors and chat bubbles
/// (UID-002). Every pair is checked against WCAG AA in the contrast test
/// (UID-007).
class RelaySemanticColors extends ThemeExtension<RelaySemanticColors> {
  const RelaySemanticColors({
    required this.success,
    required this.warning,
    required this.bubbleOutgoing,
    required this.onBubbleOutgoing,
    required this.bubbleIncoming,
    required this.onBubbleIncoming,
  });

  /// Builds bubble roles from the scheme so they inherit its contrast.
  factory RelaySemanticColors.fromScheme(
    ColorScheme scheme, {
    required Color success,
    required Color warning,
  }) {
    return RelaySemanticColors(
      success: success,
      warning: warning,
      bubbleOutgoing: scheme.primaryContainer,
      onBubbleOutgoing: scheme.onPrimaryContainer,
      bubbleIncoming: scheme.surfaceContainerHigh,
      onBubbleIncoming: scheme.onSurface,
    );
  }

  /// The theme's extension, or one derived from the scheme when absent.
  static RelaySemanticColors of(BuildContext context) {
    final existing = Theme.of(context).extension<RelaySemanticColors>();
    if (existing != null) return existing;
    final scheme = Theme.of(context).colorScheme;
    return RelaySemanticColors.fromScheme(
      scheme,
      success: scheme.primary,
      warning: scheme.tertiary,
    );
  }

  final Color success;
  final Color warning;
  final Color bubbleOutgoing;
  final Color onBubbleOutgoing;
  final Color bubbleIncoming;
  final Color onBubbleIncoming;

  @override
  RelaySemanticColors copyWith({
    Color? success,
    Color? warning,
    Color? bubbleOutgoing,
    Color? onBubbleOutgoing,
    Color? bubbleIncoming,
    Color? onBubbleIncoming,
  }) {
    return RelaySemanticColors(
      success: success ?? this.success,
      warning: warning ?? this.warning,
      bubbleOutgoing: bubbleOutgoing ?? this.bubbleOutgoing,
      onBubbleOutgoing: onBubbleOutgoing ?? this.onBubbleOutgoing,
      bubbleIncoming: bubbleIncoming ?? this.bubbleIncoming,
      onBubbleIncoming: onBubbleIncoming ?? this.onBubbleIncoming,
    );
  }

  @override
  RelaySemanticColors lerp(
    ThemeExtension<RelaySemanticColors>? other,
    double t,
  ) {
    if (other is! RelaySemanticColors) return this;
    return RelaySemanticColors(
      success: Color.lerp(success, other.success, t)!,
      warning: Color.lerp(warning, other.warning, t)!,
      bubbleOutgoing: Color.lerp(bubbleOutgoing, other.bubbleOutgoing, t)!,
      onBubbleOutgoing: Color.lerp(
        onBubbleOutgoing,
        other.onBubbleOutgoing,
        t,
      )!,
      bubbleIncoming: Color.lerp(bubbleIncoming, other.bubbleIncoming, t)!,
      onBubbleIncoming: Color.lerp(
        onBubbleIncoming,
        other.onBubbleIncoming,
        t,
      )!,
    );
  }
}
