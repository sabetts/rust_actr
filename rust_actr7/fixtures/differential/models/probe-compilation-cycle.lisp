(clear-all)

(define-model probe-compilation-cycle
  (sgp :seed (100 0) :v nil :esc t :epl t :pct nil)

  (chunk-type probe-goal state)
  (add-dm (start isa probe-goal state start))
  (goal-focus start)

  (p cycle-start
    =goal>
      isa probe-goal
      state start
    ==>
    =goal>
      state middle)

  (p cycle-finish
    =goal>
      isa probe-goal
      state middle
    ==>
    =goal>
      state start))
