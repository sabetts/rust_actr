(defun probe-sim (a b)
  (if (and (numberp a) (numberp b))
      -0.1
      nil))

(defun probe-create ()
  (add-dm-fct (list (list 'isa 'item 'value 2 'category 1))))

(add-act-r-command "probe-sim" 'probe-sim "probe similarity hook")
(add-act-r-command "probe-create" 'probe-create "probe model-body command")
