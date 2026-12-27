import 'package:flutter/semantics.dart';
import 'package:material_ui/material_ui.dart';

import '../feedback/relay_haptics.dart';
import '../motion/relay_motion.dart';
import '../tokens/relay_layout.dart';
import '../tokens/relay_radius.dart';
import '../tokens/relay_semantic_colors.dart';
import '../tokens/relay_size.dart';
import '../tokens/relay_spacing.dart';
import 'relay_badge.dart';

/// One destination and its accessible badge description.
class RelayNavItem {
  const RelayNavItem({
    required this.icon,
    required this.selectedIcon,
    required this.label,
    required this.semantics,
    this.count = 0,
    this.dot = false,
  });

  final Widget icon;
  final Widget selectedIcon;
  final String label;
  final String semantics;
  final int count;
  final bool dot;
}

/// Adaptive bottom navigation for the main destinations.
class RelayNavBar extends StatelessWidget {
  const RelayNavBar({
    super.key,
    required this.items,
    required this.selectedIndex,
    required this.onSelected,
  });

  final List<RelayNavItem> items;
  final int selectedIndex;
  final ValueChanged<int> onSelected;

  @override
  Widget build(BuildContext context) {
    final media = MediaQuery.of(context);
    final docked =
        media.textScaler.scale(1) > RelayLayout.navDockTextScale ||
        media.size.height < RelayLayout.navDockHeight ||
        media.size.width < RelayLayout.navDockWidth;
    final scheme = Theme.of(context).colorScheme;
    final pillAlignment = items.length <= 1
        ? 0.0
        : -1 + 2 * selectedIndex / (items.length - 1);
    final bar = Padding(
      padding: EdgeInsets.fromLTRB(
        docked ? 0 : RelaySpacing.lg,
        0,
        docked ? 0 : RelaySpacing.lg,
        docked ? 0 : media.padding.bottom + RelaySpacing.sm,
      ),
      child: Align(
        alignment: Alignment.bottomCenter,
        widthFactor: 1,
        heightFactor: 1,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            maxWidth: docked ? double.infinity : RelayLayout.formWidth,
            minHeight: RelaySize.navigationBar,
          ),
          child: Material(
            color: scheme.surfaceContainerLowest,
            elevation: 6,
            shadowColor: scheme.shadow.withValues(alpha: .22),
            borderRadius: docked
                ? const BorderRadius.vertical(
                    top: Radius.circular(RelayRadius.lg),
                  )
                : BorderRadius.circular(RelayRadius.pill),
            clipBehavior: Clip.antiAlias,
            child: Padding(
              padding: EdgeInsets.fromLTRB(
                RelaySpacing.navigationInset,
                RelaySpacing.navigationInset,
                RelaySpacing.navigationInset,
                docked
                    ? media.padding.bottom + RelaySpacing.navigationInset
                    : RelaySpacing.navigationInset,
              ),
              child: Stack(
                children: [
                  Positioned.fill(
                    child: AnimatedAlign(
                      duration: RelayMotion.of(context, RelayMotion.short),
                      curve: RelayMotion.standard,
                      alignment: AlignmentDirectional(pillAlignment, 0),
                      child: FractionallySizedBox(
                        widthFactor: 1 / items.length,
                        heightFactor: 1,
                        child: DecoratedBox(
                          decoration: BoxDecoration(
                            color: scheme.primaryContainer,
                            borderRadius: BorderRadius.circular(
                              RelayRadius.pill,
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                  Row(
                    crossAxisAlignment: CrossAxisAlignment.center,
                    children: [
                      for (var i = 0; i < items.length; i++)
                        Expanded(
                          child: Semantics(
                            container: true,
                            role: SemanticsRole.tab,
                            selected: i == selectedIndex,
                            inMutuallyExclusiveGroup: true,
                            label: items[i].semantics,
                            onTap: () {
                              RelayHaptics.navigation();
                              onSelected(i);
                            },
                            child: ExcludeSemantics(
                              child: InkWell(
                                onTap: () {
                                  RelayHaptics.navigation();
                                  onSelected(i);
                                },
                                borderRadius: BorderRadius.circular(
                                  RelayRadius.pill,
                                ),
                                child: AnimatedContainer(
                                  duration: RelayMotion.of(
                                    context,
                                    RelayMotion.short,
                                  ),
                                  curve: RelayMotion.standard,
                                  constraints: const BoxConstraints(
                                    minHeight: RelaySize.navigationItem,
                                  ),
                                  padding: const EdgeInsets.symmetric(
                                    horizontal:
                                        RelaySpacing.navigationItemInset,
                                    vertical: RelaySpacing.xs,
                                  ),
                                  decoration: BoxDecoration(
                                    borderRadius: BorderRadius.circular(
                                      RelayRadius.pill,
                                    ),
                                  ),
                                  child: Column(
                                    mainAxisSize: MainAxisSize.min,
                                    children: [
                                      Badge(
                                        backgroundColor: RelaySemanticColors.of(
                                          context,
                                        ).unreadBadge,
                                        textColor: RelaySemanticColors.of(
                                          context,
                                        ).onUnreadBadge,
                                        isLabelVisible:
                                            items[i].dot || items[i].count > 0,
                                        label: items[i].count > 0
                                            ? Text(
                                                RelayBadge.textOf(
                                                  items[i].count,
                                                ),
                                              )
                                            : null,
                                        child: IconTheme(
                                          data: IconThemeData(
                                            size: RelaySize.icon,
                                            color: i == selectedIndex
                                                ? scheme.primary
                                                : scheme.onSurfaceVariant,
                                          ),
                                          child: i == selectedIndex
                                              ? items[i].selectedIcon
                                              : items[i].icon,
                                        ),
                                      ),
                                      const SizedBox(
                                        height:
                                            RelaySpacing.navigationItemInset,
                                      ),
                                      Text(
                                        items[i].label,
                                        textAlign: TextAlign.center,
                                        style: Theme.of(context)
                                            .textTheme
                                            .labelMedium
                                            ?.copyWith(
                                              color: i == selectedIndex
                                                  ? scheme.onPrimaryContainer
                                                  : scheme.onSurfaceVariant,
                                              fontWeight: i == selectedIndex
                                                  ? FontWeight.w600
                                                  : null,
                                            ),
                                      ),
                                    ],
                                  ),
                                ),
                              ),
                            ),
                          ),
                        ),
                    ],
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
    if (docked) return bar;
    // The page scrolls away under the floating bar: it fades out behind it, so
    // that nothing shows through, beside or below it.
    final ground = Theme.of(context).scaffoldBackgroundColor;
    return Stack(
      children: [
        Positioned.fill(
          // Beside the bar the page still takes taps.
          child: IgnorePointer(
            child: DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  colors: [ground.withValues(alpha: 0), ground],
                  stops: const [0, .4],
                ),
              ),
            ),
          ),
        ),
        bar,
      ],
    );
  }
}
