import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../components/relay_loading_view.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_spacing.dart';
import 'relay_mark.dart';

/// The Flutter continuation of the native splash (`design/16` §5,
/// `design/13` §1): the `brandSplash` background with [RelayMark] at
/// [markSize] (the 108-unit viewport at 288 dp, the size of every native
/// splash surface) in `brandGlyphOnSplash`, centered, so the glyph never
/// jumps at the handoff. After [statusDelay] a compact loading row with
/// [statusLabel] appears near the bottom in the same brand pair. The status
/// bar icons contrast with the splash color.
class RelaySplash extends StatefulWidget {
  const RelaySplash({
    super.key,
    required this.statusLabel,
    this.statusDelay = defaultStatusDelay,
  });

  /// The splash viewport, identical to `ic_splash.xml` and the iOS launch
  /// image.
  static const double markSize = 288;

  static const Duration defaultStatusDelay = Duration(milliseconds: 1500);

  final String statusLabel;
  final Duration statusDelay;

  @override
  State<RelaySplash> createState() => _RelaySplashState();
}

class _RelaySplashState extends State<RelaySplash> {
  Timer? _timer;
  bool _showStatus = false;

  @override
  void initState() {
    super.initState();
    _timer = Timer(widget.statusDelay, () {
      if (mounted) setState(() => _showStatus = true);
    });
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final colors = RelaySemanticColors.of(context);
    final background = colors.brandSplash;
    final glyph = colors.brandGlyphOnSplash;
    final overlay =
        ThemeData.estimateBrightnessForColor(background) == Brightness.dark
        ? SystemUiOverlayStyle.light
        : SystemUiOverlayStyle.dark;
    return AnnotatedRegion<SystemUiOverlayStyle>(
      value: overlay.copyWith(
        statusBarColor: background,
        systemNavigationBarColor: background,
        systemStatusBarContrastEnforced: false,
        systemNavigationBarContrastEnforced: false,
      ),
      child: ColoredBox(
        color: background,
        child: Stack(
          fit: StackFit.expand,
          children: [
            Center(
              child: ExcludeSemantics(
                child: RelayMark(size: RelaySplash.markSize, color: glyph),
              ),
            ),
            if (_showStatus)
              Positioned(
                left: 0,
                right: 0,
                bottom: 0,
                child: SafeArea(
                  top: false,
                  child: Padding(
                    padding: const EdgeInsets.only(bottom: RelaySpacing.xxl),
                    child: Theme(
                      data: theme.copyWith(
                        colorScheme: theme.colorScheme.copyWith(
                          primary: glyph,
                          onSurfaceVariant: glyph,
                        ),
                      ),
                      child: RelayLoadingView(
                        label: widget.statusLabel,
                        compact: true,
                      ),
                    ),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }
}
