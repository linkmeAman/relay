import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../../app/router/routes.dart';

/// "Back to sign in" from a screen Sign in opened (`design/12` §4): back
/// returns to Sign in; with nothing below, Sign in replaces the stack.
void backToSignIn(BuildContext context) {
  if (context.canPop()) {
    context.pop();
  } else {
    context.goNamed(AppRoutes.signInName);
  }
}
