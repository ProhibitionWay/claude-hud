import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fake.dart';

void main() {
  testWidgets('a question can be hidden and shown again, unanswered and with what was written', (t) async {
    final pc = await open(t, tab: {
      'ask': {
        'id': 'q',
        'kind': 'questions',
        'questions': [
          {'question': 'Which colour?', 'multiSelect': false, 'options': [{'label': 'Red'}, {'label': 'Blue'}]},
        ],
      },
    });
    await settle(t);
    await t.enterText(find.widgetWithText(TextField, 'Something else'), 'Green');
    await t.pump();
    await t.tap(find.text('Hide'));
    await settle(t);
    expect(find.text('Which colour?'), findsNothing);
    expect(find.text('Claude waits for your answer'), findsOneWidget);
    expect(fake.said.where((s) => s['do'] == 'answer'), isEmpty);

    await t.tap(find.text('Show'));
    await settle(t);
    expect(find.text('Which colour?'), findsOneWidget);
    expect(find.text('Green'), findsOneWidget);
    await t.tap(find.text('Answer'));
    await settle(t);
    expect(fake.said.singleWhere((s) => s['do'] == 'answer')['answers'], ['Green']);
    await end(t, pc);
  });
}
