(clear-all)

(define-model probe-sim-hook-command
  (sgp :v nil :esc t :mp 1 :sim-hook "probe-sim")

  (chunk-type item value category)
  (chunk-type probe-goal state found)
  (add-dm (start isa probe-goal state start))

  (call-act-r-command "probe-create")

  (p retrieve
    =goal>
      isa probe-goal
      state start
    ==>
    +retrieval>
      isa item
      value 1
    =goal>
      state retrieving)

  (p harvest
    =goal>
      isa probe-goal
      state retrieving
    =retrieval>
      isa item
      value =v
    ==>
    =goal>
      state done
      found =v)
)
