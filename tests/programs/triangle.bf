Prints a triangle of stars using nested loops
Cells: 0 rows left; 1 stars in this row; 2 scratch; 3 newline; 4 star; 5 scratch

>>>++++++++++                 cell 3 = 10
>>++++++[<+++++++>-]<         cell 4 = 6 * 7 = 42
<<<<+++++                     cell 0 = 5
[
  >+                          one more star than the last row
  [>+>>.<<<-]                 print them while moving the count to cell 2
  >[<+>-]                     move it back
  >.<<<-                      newline and next row
]
