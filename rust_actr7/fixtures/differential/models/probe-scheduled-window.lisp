(clear-all)

(define-model probe-scheduled-window
  (sgp :v nil)

  (chunk-type probe-goal state)
  (add-dm (start isa probe-goal state start))
  (goal-focus start))
